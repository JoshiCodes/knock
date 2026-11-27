//! AWS Signature Version 4.

use super::{AuthDebug, Res, Sent, Step, StepStatus};
use crate::model::AuthConfig;
use crate::prepare::{Prepared, PreparedBody};
use hmac::{Hmac, Mac};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;

/// Everything except A-Z a-z 0-9 - _ . ~
const RFC3986: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');

const UNSIGNED: &str = "UNSIGNED-PAYLOAD";
const PRESIGN_EXPIRES: &str = "3600";

fn enc(s: &str) -> String {
    utf8_percent_encode(s, RFC3986).to_string()
}

fn hmac(key: &[u8], msg: &str) -> Vec<u8> {
    // HMAC accepts keys of any length.
    let mut m = HmacSha256::new_from_slice(key).unwrap_or_else(|_| unreachable!());
    m.update(msg.as_bytes());
    m.finalize().into_bytes().to_vec()
}

fn sha256_hex(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}

fn decode(s: &str) -> String {
    percent_encoding::percent_decode_str(s).decode_utf8_lossy().into_owned()
}

pub(crate) struct Credentials<'a> {
    pub secret_key: &'a str,
    pub region: &'a str,
    pub service: &'a str,
}

pub(crate) struct Signed {
    pub canonical_request: String,
    pub string_to_sign: String,
    pub scope: String,
    pub signed_headers: String,
    /// (label, hex) for kDate, kRegion, kService, kSigning
    pub keys: Vec<(String, String)>,
    pub signature: String,
}

fn canonical_uri(path: &str, service: &str) -> String {
    if path.is_empty() {
        return "/".into();
    }
    let segments = path.split('/').map(|seg| {
        if service == "s3" {
            enc(&decode(seg))
        } else {
            // Non-S3 services encode the already encoded path a second time.
            enc(&enc(&decode(seg)))
        }
    });
    segments.collect::<Vec<_>>().join("/")
}

fn canonical_query(query: Option<&str>) -> String {
    let mut pairs: Vec<(String, String)> = query
        .unwrap_or_default()
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (enc(&decode(&k.replace('+', " "))), enc(&decode(&v.replace('+', " "))))
        })
        .collect();
    pairs.sort();
    pairs.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
}

fn trim_value(v: &str) -> String {
    v.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Pure signing: canonical request, string to sign, key derivation and
/// signature for the given request parts and timestamp (`YYYYMMDDTHHMMSSZ`).
pub(crate) fn sign(
    method: &str,
    url: &url::Url,
    headers: &[(String, String)],
    payload_hash: &str,
    creds: &Credentials<'_>,
    amz_date: &str,
) -> Signed {
    let date = &amz_date[..amz_date.len().min(8)];
    let mut hs: Vec<(String, String)> = Vec::new();
    for (k, v) in headers {
        let k = k.to_ascii_lowercase();
        let v = trim_value(v);
        match hs.iter_mut().find(|(n, _)| *n == k) {
            Some((_, existing)) => {
                existing.push(',');
                existing.push_str(&v);
            }
            None => hs.push((k, v)),
        }
    }
    hs.sort_by(|a, b| a.0.cmp(&b.0));
    let canonical_headers: String = hs.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let signed_headers = hs.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(";");

    let canonical_request = format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        method.to_ascii_uppercase(),
        canonical_uri(url.path(), creds.service),
        canonical_query(url.query()),
        canonical_headers,
        signed_headers,
        payload_hash
    );
    let scope = format!("{date}/{}/{}/aws4_request", creds.region, creds.service);
    let string_to_sign =
        format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}", sha256_hex(canonical_request.as_bytes()));

    let k_date = hmac(format!("AWS4{}", creds.secret_key).as_bytes(), date);
    let k_region = hmac(&k_date, creds.region);
    let k_service = hmac(&k_region, creds.service);
    let k_signing = hmac(&k_service, "aws4_request");
    let signature = hex::encode(hmac(&k_signing, &string_to_sign));
    let keys = vec![
        (format!("kDate = HMAC(\"AWS4\" + secret, \"{date}\")"), hex::encode(&k_date)),
        (format!("kRegion = HMAC(kDate, \"{}\")", creds.region), hex::encode(&k_region)),
        (format!("kService = HMAC(kRegion, \"{}\")", creds.service), hex::encode(&k_service)),
        ("kSigning = HMAC(kService, \"aws4_request\")".to_string(), hex::encode(&k_signing)),
    ];
    Signed { canonical_request, string_to_sign, scope, signed_headers, keys, signature }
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
    v.trim().to_string()
}

pub(super) fn apply(cfg: &AuthConfig, p: &mut Prepared, res: &Res<'_>, dbg: &mut AuthDebug) {
    let started = std::time::Instant::now();
    let access_key = field(dbg, res, "access_key", true);
    let secret_key = field(dbg, res, "secret_key", true);
    let session_token = field(dbg, res, "session_token", false);
    let region = field(dbg, res, "region", true);
    let service = field(dbg, res, "service", true);
    let presign = cfg.str("sign_in") == Some("query");

    if region.is_empty() || service.is_empty() {
        dbg.steps.push(
            Step::new("canonical", "Canonical request", StepStatus::Error, "region or service is empty")
                .hint("Set region (e.g. eu-central-1) and service (e.g. s3, execute-api, lambda) in the auth settings."),
        );
        return;
    }
    let mut url = match url::Url::parse(&p.url) {
        Ok(u) => u,
        Err(e) => {
            dbg.steps.push(
                Step::new("canonical", "Canonical request", StepStatus::Error, format!("invalid URL: {e}"))
                    .hint("SigV4 signs the full URL. Make sure it is absolute and every variable in it resolves."),
            );
            return;
        }
    };
    let host = match (url.host_str(), url.port()) {
        (Some(h), Some(port)) => format!("{h}:{port}"),
        (Some(h), None) => h.to_string(),
        (None, _) => {
            dbg.steps.push(
                Step::new("canonical", "Canonical request", StepStatus::Error, "the URL has no host")
                    .hint("SigV4 signs the host header. Use an absolute URL such as https://s3.amazonaws.com/bucket/key."),
            );
            return;
        }
    };

    let amz_date = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let payload_hash = match &p.body {
        PreparedBody::Multipart { .. } => UNSIGNED.to_string(),
        _ if presign && service == "s3" => UNSIGNED.to_string(),
        _ => sha256_hex(p.body_bytes()),
    };
    let creds = Credentials { secret_key: &secret_key, region: &region, service: &service };
    let date = &amz_date[..8];
    let scope = format!("{date}/{region}/{service}/aws4_request");

    let mut attached: Vec<(&str, String, String)> = Vec::new();
    let signed = if presign {
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("X-Amz-Algorithm", "AWS4-HMAC-SHA256");
            q.append_pair("X-Amz-Credential", &format!("{access_key}/{scope}"));
            q.append_pair("X-Amz-Date", &amz_date);
            q.append_pair("X-Amz-Expires", PRESIGN_EXPIRES);
            if !session_token.is_empty() {
                q.append_pair("X-Amz-Security-Token", &session_token);
            }
            q.append_pair("X-Amz-SignedHeaders", "host");
        }
        let s = sign(&p.method, &url, &[("host".into(), host.clone())], &payload_hash, &creds, &amz_date);
        url.query_pairs_mut().append_pair("X-Amz-Signature", &s.signature);
        p.url = url.to_string();
        attached.push(("query", "X-Amz-Credential".into(), format!("{access_key}/{scope}")));
        if !session_token.is_empty() {
            attached.push(("query", "X-Amz-Security-Token".into(), session_token.clone()));
        }
        attached.push(("query", "X-Amz-Signature".into(), s.signature.clone()));
        s
    } else {
        p.set_header("x-amz-date", &amz_date);
        p.set_header("x-amz-content-sha256", &payload_hash);
        if !session_token.is_empty() {
            p.set_header("x-amz-security-token", &session_token);
        }
        let mut to_sign: Vec<(String, String)> = vec![("host".into(), host.clone())];
        for (k, v) in &p.headers {
            let l = k.to_ascii_lowercase();
            if l == "host" || l == "authorization" || l == "user-agent" || l == "expect" {
                continue;
            }
            if l.starts_with("x-amz-") || l == "content-type" || l == "content-md5" || l == "range" {
                to_sign.push((k.clone(), v.clone()));
            }
        }
        let s = sign(&p.method, &url, &to_sign, &payload_hash, &creds, &amz_date);
        let value = format!(
            "AWS4-HMAC-SHA256 Credential={access_key}/{}, SignedHeaders={}, Signature={}",
            s.scope, s.signed_headers, s.signature
        );
        p.set_header("Authorization", &value);
        attached.push(("header", "x-amz-date".into(), amz_date.clone()));
        attached.push(("header", "x-amz-content-sha256".into(), payload_hash.clone()));
        if !session_token.is_empty() {
            attached.push(("header", "x-amz-security-token".into(), session_token.clone()));
        }
        attached.push(("header", "Authorization".into(), value));
        s
    };

    dbg.steps.push(
        Step::new(
            "canonical",
            "Canonical request",
            StepStatus::Ok,
            format!("{} {}, signed headers {}", p.method.to_ascii_uppercase(), url.path(), signed.signed_headers),
        )
        .data(serde_json::json!({
            "text": signed.canonical_request,
            "payload_hash": payload_hash,
            "signed_headers": signed.signed_headers,
            "sign_in": if presign { "query" } else { "header" },
        })),
    );
    dbg.steps.push(
        Step::new("string_to_sign", "String to sign", StepStatus::Ok, format!("scope {}", signed.scope))
            .data(serde_json::json!({ "text": signed.string_to_sign, "date": amz_date, "scope": signed.scope })),
    );
    dbg.steps.push(
        Step::new("signing_key", "Signing key derivation", StepStatus::Ok, "four HMAC-SHA256 rounds from the secret key")
            .data(serde_json::json!(signed
                .keys
                .iter()
                .map(|(label, hex)| serde_json::json!({ "step": label, "hex": hex }))
                .collect::<Vec<_>>())),
    );
    dbg.steps.push(
        Step::new(
            "signature",
            "Signature",
            StepStatus::Ok,
            format!("HMAC(kSigning, string to sign), sent as {}", if presign { "query" } else { "header" }),
        )
        .data(serde_json::json!({ "signature": signed.signature }))
        .took(started),
    );
    for (location, name, value) in attached {
        dbg.sent.push(Sent { location: location.into(), name, value });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // GET iam ListUsers example from the AWS SigV4 documentation.
    #[test]
    fn aws_documented_example() {
        let url = url::Url::parse("https://iam.amazonaws.com/?Action=ListUsers&Version=2010-05-08").unwrap();
        let headers = vec![
            ("Host".to_string(), "iam.amazonaws.com".to_string()),
            ("Content-Type".to_string(), "application/x-www-form-urlencoded; charset=utf-8".to_string()),
            ("X-Amz-Date".to_string(), "20150830T123600Z".to_string()),
        ];
        let creds = Credentials {
            secret_key: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY",
            region: "us-east-1",
            service: "iam",
        };
        let s = sign("GET", &url, &headers, &sha256_hex(b""), &creds, "20150830T123600Z");
        assert_eq!(
            s.canonical_request,
            "GET\n/\nAction=ListUsers&Version=2010-05-08\ncontent-type:application/x-www-form-urlencoded; charset=utf-8\nhost:iam.amazonaws.com\nx-amz-date:20150830T123600Z\n\ncontent-type;host;x-amz-date\ne3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            s.string_to_sign,
            "AWS4-HMAC-SHA256\n20150830T123600Z\n20150830/us-east-1/iam/aws4_request\nf536975d06c0309214f805bb90ccff089219ecd68b2577efef23edd43b7e1a59"
        );
        assert_eq!(s.keys[3].1, "c4afb1cc5771d871763a393e44b703571b55cc28424d1a5e86da6ed3c154a4b9");
        assert_eq!(s.signature, "5d672d79c15b13162d9279b0855cfba6789a8edb4c82c400e06b5924a6f2b5d7");
    }

    // Presigned GET example from the S3 SigV4 query-string documentation.
    #[test]
    fn s3_presigned_example() {
        let mut url = url::Url::parse("https://examplebucket.s3.amazonaws.com/test.txt").unwrap();
        url.query_pairs_mut()
            .append_pair("X-Amz-Algorithm", "AWS4-HMAC-SHA256")
            .append_pair("X-Amz-Credential", "AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request")
            .append_pair("X-Amz-Date", "20130524T000000Z")
            .append_pair("X-Amz-Expires", "86400")
            .append_pair("X-Amz-SignedHeaders", "host");
        let creds = Credentials {
            secret_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            region: "us-east-1",
            service: "s3",
        };
        let headers = vec![("host".to_string(), "examplebucket.s3.amazonaws.com".to_string())];
        let s = sign("GET", &url, &headers, UNSIGNED, &creds, "20130524T000000Z");
        assert_eq!(s.signature, "aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404");
    }

    #[test]
    fn uri_and_query_encoding() {
        assert_eq!(canonical_uri("/a b/c%2Fd", "s3"), "/a%20b/c%2Fd");
        assert_eq!(canonical_uri("/a b", "execute-api"), "/a%2520b");
        assert_eq!(canonical_uri("", "s3"), "/");
        assert_eq!(canonical_query(Some("b=2&a=x y&a=1&c")), "a=1&a=x%20y&b=2&c=");
    }
}
