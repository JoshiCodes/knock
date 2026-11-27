//! OAuth 1.0a request signing (RFC 5849).

use super::{AuthDebug, Res, Sent, Step, StepStatus};
use crate::model::AuthConfig;
use crate::prepare::{Prepared, PreparedBody};
use base64::Engine;
use hmac::{Hmac, Mac};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use rand::RngCore;
use rsa::pkcs1::DecodeRsaPrivateKey;
use rsa::pkcs8::DecodePrivateKey;
use rsa::signature::{SignatureEncoding, Signer};
use rsa::RsaPrivateKey;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::path::Path;

/// Everything except A-Z a-z 0-9 - _ . ~ (RFC 5849 section 3.6)
const RFC3986: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');

fn enc(s: &str) -> String {
    utf8_percent_encode(s, RFC3986).to_string()
}

fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Method {
    HmacSha1,
    HmacSha256,
    RsaSha1,
    RsaSha256,
    Plaintext,
}

impl Method {
    fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "" | "HMAC-SHA1" => Some(Self::HmacSha1),
            "HMAC-SHA256" => Some(Self::HmacSha256),
            "RSA-SHA1" => Some(Self::RsaSha1),
            "RSA-SHA256" => Some(Self::RsaSha256),
            "PLAINTEXT" => Some(Self::Plaintext),
            _ => None,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::HmacSha1 => "HMAC-SHA1",
            Self::HmacSha256 => "HMAC-SHA256",
            Self::RsaSha1 => "RSA-SHA1",
            Self::RsaSha256 => "RSA-SHA256",
            Self::Plaintext => "PLAINTEXT",
        }
    }
    fn is_rsa(self) -> bool {
        matches!(self, Self::RsaSha1 | Self::RsaSha256)
    }
    fn body_hash(self, body: &[u8]) -> String {
        match self {
            Self::HmacSha256 | Self::RsaSha256 => b64(&Sha256::digest(body)),
            _ => b64(&Sha1::digest(body)),
        }
    }
}

/// Base string URI (section 3.4.1.2): lowercase scheme and host, default port
/// dropped, no query or fragment.
fn base_uri(u: &url::Url) -> String {
    let scheme = u.scheme().to_ascii_lowercase();
    let host = u.host_str().unwrap_or_default().to_ascii_lowercase();
    match u.port() {
        Some(p) => format!("{scheme}://{host}:{p}{}", u.path()),
        None => format!("{scheme}://{host}{}", u.path()),
    }
}

/// Normalized parameter string (section 3.4.1.3.2).
fn normalize(params: &[(String, String)]) -> String {
    let mut enc_params: Vec<(String, String)> = params.iter().map(|(k, v)| (enc(k), enc(v))).collect();
    enc_params.sort();
    enc_params.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
}

fn base_string(method: &str, u: &url::Url, params: &[(String, String)]) -> String {
    format!("{}&{}&{}", method.to_ascii_uppercase(), enc(&base_uri(u)), enc(&normalize(params)))
}

fn hmac_b64<M: Mac + hmac::digest::KeyInit>(key: &str, msg: &str) -> String {
    let mut m = <M as Mac>::new_from_slice(key.as_bytes()).unwrap_or_else(|_| unreachable!());
    m.update(msg.as_bytes());
    b64(&m.finalize().into_bytes())
}

fn rsa_key(pem: &str) -> Result<RsaPrivateKey, String> {
    RsaPrivateKey::from_pkcs8_pem(pem)
        .or_else(|_| RsaPrivateKey::from_pkcs1_pem(pem))
        .map_err(|e| e.to_string())
}

fn sign(method: Method, base: &str, key: &str, rsa: Option<&RsaPrivateKey>) -> Result<String, String> {
    match method {
        Method::HmacSha1 => Ok(hmac_b64::<Hmac<Sha1>>(key, base)),
        Method::HmacSha256 => Ok(hmac_b64::<Hmac<Sha256>>(key, base)),
        Method::Plaintext => Ok(key.to_string()),
        Method::RsaSha1 | Method::RsaSha256 => {
            let k = rsa.ok_or("no RSA key loaded")?.clone();
            let sig = if method == Method::RsaSha1 {
                rsa::pkcs1v15::SigningKey::<Sha1>::new(k).try_sign(base.as_bytes()).map(|s| s.to_vec())
            } else {
                rsa::pkcs1v15::SigningKey::<Sha256>::new(k).try_sign(base.as_bytes()).map(|s| s.to_vec())
            };
            sig.map(|s| b64(&s)).map_err(|e| e.to_string())
        }
    }
}

fn is_form(p: &Prepared) -> bool {
    p.header("Content-Type")
        .map(|c| c.to_ascii_lowercase().starts_with("application/x-www-form-urlencoded"))
        .unwrap_or(false)
}

fn field(dbg: &mut AuthDebug, res: &Res<'_>, name: &str, required: bool) -> String {
    let (v, missing) = res(name);
    if !missing.is_empty() {
        dbg.warnings.push(format!(
            "{name}: variable {} is not defined, sent as literal text",
            missing.iter().map(|m| format!("{{{{{m}}}}}")).collect::<Vec<_>>().join(", ")
        ));
    } else if v.is_empty() && required {
        dbg.warnings.push(format!("{name} resolved to an empty value"));
    }
    v
}

pub(super) fn apply(cfg: &AuthConfig, p: &mut Prepared, res: &Res<'_>, root: &Path, dbg: &mut AuthDebug) {
    let started = std::time::Instant::now();
    let method_name = cfg.str("signature_method").unwrap_or("HMAC-SHA1");
    let Some(method) = Method::parse(method_name) else {
        dbg.steps.push(
            Step::new("params", "Collect parameters", StepStatus::Error, format!("signature method '{method_name}' is not supported"))
                .hint("Use HMAC-SHA1, HMAC-SHA256, RSA-SHA1, RSA-SHA256 or PLAINTEXT."),
        );
        return;
    };
    let consumer_key = field(dbg, res, "consumer_key", true);
    let consumer_secret = field(dbg, res, "consumer_secret", !method.is_rsa());
    let token = field(dbg, res, "token", false);
    let token_secret = field(dbg, res, "token_secret", false);
    let realm = field(dbg, res, "realm", false);
    let callback = field(dbg, res, "callback", false);
    let verifier = field(dbg, res, "verifier", false);
    let add_to = cfg.str("add_to").unwrap_or("header");
    let u = match url::Url::parse(&p.url) {
        Ok(u) => u,
        Err(e) => {
            dbg.steps.push(
                Step::new("params", "Collect parameters", StepStatus::Error, format!("invalid URL: {e}"))
                    .hint("OAuth 1.0a signs the full URL. Make sure it is absolute and every variable in it resolves."),
            );
            return;
        }
    };

    let rsa = if method.is_rsa() {
        let (pk, _) = res("private_key");
        if pk.trim().is_empty() {
            dbg.steps.push(
                Step::new("sign", "Sign request", StepStatus::Error, "no private key set")
                    .hint(format!("{} needs an RSA private key in PEM format: a file path relative to the collection, or the PEM text itself.", method.name())),
            );
            return;
        }
        let (pem, from) = match super::jwt::load_pem(&pk, root) {
            Ok(x) => x,
            Err(e) => {
                dbg.steps.push(
                    Step::new("sign", "Sign request", StepStatus::Error, e)
                        .hint("The private key path is resolved relative to the collection folder. Check that the file exists, or paste the PEM text starting with -----BEGIN."),
                );
                return;
            }
        };
        match rsa_key(&pem) {
            Ok(k) => Some(k),
            Err(e) => {
                dbg.steps.push(
                    Step::new("sign", "Sign request", StepStatus::Error, format!("cannot load RSA key: {e}"))
                        .hint(format!("{from} must hold an unencrypted RSA private key (BEGIN PRIVATE KEY or BEGIN RSA PRIVATE KEY).")),
                );
                return;
            }
        }
    } else {
        None
    };

    let form = is_form(p);
    if add_to == "body" && !form && !p.body_bytes().is_empty() {
        dbg.steps.push(
            Step::new("params", "Collect parameters", StepStatus::Error, "body placement needs a form body")
                .hint("OAuth parameters can only go into an application/x-www-form-urlencoded body. Switch the body to form-urlencoded or add the parameters to the header."),
        );
        return;
    }
    if add_to == "body" && matches!(p.body, PreparedBody::Multipart { .. }) {
        dbg.steps.push(
            Step::new("params", "Collect parameters", StepStatus::Error, "body placement needs a form body")
                .hint("Multipart bodies cannot carry OAuth parameters. Add them to the header or the query instead."),
        );
        return;
    }

    let mut nonce = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut nonce);
    let mut oauth: Vec<(String, String)> = vec![("oauth_consumer_key".into(), consumer_key)];
    if !token.is_empty() {
        oauth.push(("oauth_token".into(), token));
    }
    oauth.push(("oauth_signature_method".into(), method.name().into()));
    oauth.push(("oauth_timestamp".into(), chrono::Utc::now().timestamp().to_string()));
    oauth.push(("oauth_nonce".into(), hex::encode(nonce)));
    oauth.push(("oauth_version".into(), "1.0".into()));
    if !callback.is_empty() {
        oauth.push(("oauth_callback".into(), callback));
    }
    if !verifier.is_empty() {
        oauth.push(("oauth_verifier".into(), verifier));
    }
    if cfg.bool("include_body_hash", false) && !form {
        oauth.push(("oauth_body_hash".into(), method.body_hash(p.body_bytes())));
    }

    let mut params: Vec<(String, String)> = Vec::new();
    let mut sources: Vec<serde_json::Value> = Vec::new();
    for (k, v) in u.query_pairs() {
        sources.push(serde_json::json!({ "name": k, "value": v, "from": "query" }));
        params.push((k.into_owned(), v.into_owned()));
    }
    if form {
        for (k, v) in url::form_urlencoded::parse(p.body_bytes()) {
            sources.push(serde_json::json!({ "name": k, "value": v, "from": "body" }));
            params.push((k.into_owned(), v.into_owned()));
        }
    }
    for (k, v) in &oauth {
        sources.push(serde_json::json!({ "name": k, "value": v, "from": "oauth" }));
    }
    params.extend(oauth.iter().cloned());
    dbg.steps.push(
        Step::new("params", "Collect parameters", StepStatus::Ok, format!("{} parameters, {}", params.len(), method.name()))
            .data(serde_json::json!({ "parameters": sources, "normalized": normalize(&params) })),
    );

    let base = base_string(&p.method, &u, &params);
    dbg.steps.push(
        Step::new("base_string", "Signature base string", StepStatus::Ok, format!("{} {}", p.method.to_ascii_uppercase(), base_uri(&u)))
            .data(serde_json::json!({ "text": base })),
    );

    let key = format!("{}&{}", enc(&consumer_secret), enc(&token_secret));
    let signature = match sign(method, &base, &key, rsa.as_ref()) {
        Ok(s) => s,
        Err(e) => {
            dbg.steps.push(
                Step::new("sign", "Sign request", StepStatus::Error, format!("signing failed: {e}"))
                    .hint("Check that the private key is a valid RSA key of at least 1024 bits."),
            );
            return;
        }
    };
    let key_desc = if method.is_rsa() {
        format!("{} with the RSA private key", method.name())
    } else {
        format!("{}(consumer_secret&{}, base string)", method.name(), if token_secret.is_empty() { "" } else { "token_secret" })
    };
    dbg.steps.push(
        Step::new("sign", "Sign request", StepStatus::Ok, format!("sent as {add_to}"))
            .data(serde_json::json!({
                "method": method.name(),
                "key": key_desc,
                "signature": if method == Method::Plaintext { "•••".to_string() } else { signature.clone() },
            }))
            .took(started),
    );

    oauth.push(("oauth_signature".into(), signature));
    match add_to {
        "query" => {
            for (k, v) in &oauth {
                if let Err(e) = p.add_query(k, v) {
                    dbg.steps.push(Step::new("attach", "Attach parameters", StepStatus::Error, e.to_string()));
                    return;
                }
                dbg.sent.push(Sent { location: "query".into(), name: k.clone(), value: v.clone() });
            }
        }
        "body" => {
            let mut body = String::from_utf8_lossy(p.body_bytes()).into_owned();
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            for (k, v) in &oauth {
                ser.append_pair(k, v);
                dbg.sent.push(Sent { location: "body".into(), name: k.clone(), value: v.clone() });
            }
            if !body.is_empty() {
                body.push('&');
            }
            body.push_str(&ser.finish());
            if !form {
                p.set_header("Content-Type", "application/x-www-form-urlencoded");
            }
            p.body = PreparedBody::Bytes { preview: body.clone(), data: body.into_bytes() };
        }
        _ => {
            let mut parts = Vec::new();
            if !realm.is_empty() {
                parts.push(format!("realm=\"{}\"", realm.replace('\\', "\\\\").replace('"', "\\\"")));
            }
            parts.extend(oauth.iter().map(|(k, v)| format!("{}=\"{}\"", enc(k), enc(v))));
            let value = format!("OAuth {}", parts.join(", "));
            p.set_header("Authorization", &value);
            dbg.sent.push(Sent { location: "header".into(), name: "Authorization".into(), value });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Example from the Twitter developer docs ("Creating a signature").
    #[test]
    fn twitter_example() {
        let u = url::Url::parse("https://api.twitter.com/1.1/statuses/update.json?include_entities=true").unwrap();
        let mut params: Vec<(String, String)> = u.query_pairs().map(|(k, v)| (k.into(), v.into())).collect();
        let body = "status=Hello%20Ladies%20%2b%20Gentlemen%2c%20a%20signed%20OAuth%20request%21";
        params.extend(url::form_urlencoded::parse(body.as_bytes()).map(|(k, v)| (k.into_owned(), v.into_owned())));
        for (k, v) in [
            ("oauth_consumer_key", "xvz1evFS4wEEPTGEFPHBog"),
            ("oauth_nonce", "kYjzVBB8Y0ZFabxSWbWovY3uYSQ2pTgmZeNu2VS4cg"),
            ("oauth_signature_method", "HMAC-SHA1"),
            ("oauth_timestamp", "1318622958"),
            ("oauth_token", "370773112-GmHxMAgYyLbNEtIKZeRNFsMKPR9EyMZeS9weJAEb"),
            ("oauth_version", "1.0"),
        ] {
            params.push((k.into(), v.into()));
        }
        let base = base_string("post", &u, &params);
        assert_eq!(
            base,
            "POST&https%3A%2F%2Fapi.twitter.com%2F1.1%2Fstatuses%2Fupdate.json&include_entities%3Dtrue%26oauth_consumer_key%3Dxvz1evFS4wEEPTGEFPHBog%26oauth_nonce%3DkYjzVBB8Y0ZFabxSWbWovY3uYSQ2pTgmZeNu2VS4cg%26oauth_signature_method%3DHMAC-SHA1%26oauth_timestamp%3D1318622958%26oauth_token%3D370773112-GmHxMAgYyLbNEtIKZeRNFsMKPR9EyMZeS9weJAEb%26oauth_version%3D1.0%26status%3DHello%2520Ladies%2520%252B%2520Gentlemen%252C%2520a%2520signed%2520OAuth%2520request%2521"
        );
        let key = format!(
            "{}&{}",
            enc("kAcSOqF21Fu85e7zjz7ZN2U4ZRhfV3WpwPAoE3Z7kBw"),
            enc("LswwdoUaIvS8ltyTt5jkRh4J50vUPVVHtR2YPi5kE")
        );
        assert_eq!(sign(Method::HmacSha1, &base, &key, None).unwrap(), "hCtSmYh+iHYCEqBWrE7C7hYmtUk=");
    }

    #[test]
    fn base_uri_rules() {
        let u = url::Url::parse("HTTP://Example.COM:80/r%20v/X?id=123").unwrap();
        assert_eq!(base_uri(&u), "http://example.com/r%20v/X");
        let u = url::Url::parse("https://www.example.net:8080/?q=1").unwrap();
        assert_eq!(base_uri(&u), "https://www.example.net:8080/");
    }

    #[test]
    fn header_and_form_body() {
        let cfg: AuthConfig = serde_json::from_value(serde_json::json!({
            "type": "oauth1", "consumer_key": "ck", "consumer_secret": "cs", "token": "t", "token_secret": "ts",
            "realm": "Photos", "include_body_hash": true
        }))
        .unwrap();
        let res = |k: &str| -> (String, Vec<String>) { (cfg.string(k), vec![]) };
        let mut p = Prepared {
            method: "POST".into(),
            url: "https://example.org/x?b=2".into(),
            headers: vec![("Content-Type".into(), "application/x-www-form-urlencoded".into())],
            body: PreparedBody::Bytes { data: b"a=1".to_vec(), preview: "a=1".into() },
            settings: Default::default(),
            missing: vec![],
            cycles: vec![],
        };
        let mut dbg = AuthDebug::default();
        apply(&cfg, &mut p, &res, Path::new("."), &mut dbg);
        assert!(!dbg.failed(), "{:?}", dbg.steps);
        let h = p.header("Authorization").unwrap();
        assert!(h.starts_with("OAuth realm=\"Photos\", oauth_consumer_key=\"ck\""));
        assert!(h.contains("oauth_signature=\"") && !h.contains("oauth_body_hash"));
        let base = dbg.steps[1].data["text"].as_str().unwrap();
        assert!(base.contains("a%3D1") && base.contains("b%3D2"));
    }

    #[test]
    fn rsa_sha256_signs() {
        let mut rng = rand::thread_rng();
        let key = RsaPrivateKey::new(&mut rng, 1024).unwrap();
        let sig = sign(Method::RsaSha256, "GET&x&y", "", Some(&key)).unwrap();
        assert_eq!(base64::engine::general_purpose::STANDARD.decode(sig).unwrap().len(), 128);
        assert!(sign(Method::RsaSha1, "GET&x&y", "", None).is_err());
    }
}
