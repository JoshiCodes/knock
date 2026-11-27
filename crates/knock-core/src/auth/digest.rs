//! HTTP Digest (RFC 7616): MD5, MD5-sess, SHA-256, SHA-256-sess, qop auth / auth-int.

use super::{AuthDebug, Res, Sent, Step, StepStatus};
use crate::model::AuthConfig;
use crate::prepare::Prepared;
use md5::Md5;
use rand::RngCore;
use sha2::{Digest, Sha256};

#[derive(Debug, Default, PartialEq)]
struct Challenge {
    realm: String,
    nonce: String,
    opaque: Option<String>,
    qop: Vec<String>,
    algorithm: Option<String>,
    stale: bool,
    userhash: bool,
}

/// Splits `key=value, key="quoted, value"` pairs; keys are lowercased.
fn parse_params(s: &str) -> Option<Vec<(String, String)>> {
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    loop {
        while matches!(chars.peek(), Some(c) if c.is_whitespace() || *c == ',') {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        let mut key = String::new();
        while let Some(&c) = chars.peek() {
            if c == '=' || c.is_whitespace() {
                break;
            }
            key.push(c);
            chars.next();
        }
        while matches!(chars.peek(), Some(c) if c.is_whitespace()) {
            chars.next();
        }
        if chars.next() != Some('=') || key.is_empty() {
            return None;
        }
        while matches!(chars.peek(), Some(c) if c.is_whitespace()) {
            chars.next();
        }
        let mut value = String::new();
        if chars.peek() == Some(&'"') {
            chars.next();
            let mut closed = false;
            while let Some(c) = chars.next() {
                match c {
                    '\\' => {
                        if let Some(n) = chars.next() {
                            value.push(n);
                        }
                    }
                    '"' => {
                        closed = true;
                        break;
                    }
                    c => value.push(c),
                }
            }
            if !closed {
                return None;
            }
        } else {
            while let Some(&c) = chars.peek() {
                if c == ',' {
                    break;
                }
                value.push(c);
                chars.next();
            }
            value = value.trim().to_string();
        }
        out.push((key.to_ascii_lowercase(), value));
    }
    Some(out)
}

fn parse_challenge(header: &str) -> Result<Challenge, String> {
    let h = header.trim();
    let rest = match h.split_once(char::is_whitespace) {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("digest") => rest,
        _ if h.eq_ignore_ascii_case("digest") => "",
        _ => return Err("the challenge is not a Digest challenge".into()),
    };
    let params = parse_params(rest).ok_or("the challenge parameters are malformed")?;
    let mut c = Challenge::default();
    let mut has_nonce = false;
    for (k, v) in params {
        match k.as_str() {
            "realm" => c.realm = v,
            "nonce" => {
                c.nonce = v;
                has_nonce = true;
            }
            "opaque" => c.opaque = Some(v),
            "qop" => {
                c.qop = v.split(',').map(|q| q.trim().to_ascii_lowercase()).filter(|q| !q.is_empty()).collect()
            }
            "algorithm" => c.algorithm = Some(v),
            "stale" => c.stale = v.eq_ignore_ascii_case("true"),
            "userhash" => c.userhash = v.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }
    if !has_nonce {
        return Err("the challenge has no nonce".into());
    }
    Ok(c)
}

#[derive(Clone, Copy)]
enum Algo {
    Md5,
    Sha256,
}

impl Algo {
    fn hash(self, s: &[u8]) -> String {
        match self {
            Algo::Md5 => hex::encode(Md5::digest(s)),
            Algo::Sha256 => hex::encode(Sha256::digest(s)),
        }
    }
    fn label(self) -> &'static str {
        match self {
            Algo::Md5 => "MD5",
            Algo::Sha256 => "SHA-256",
        }
    }
}

/// (hash function, session variant, canonical name)
fn algorithm(name: &str) -> Option<(Algo, bool, &'static str)> {
    match name.to_ascii_uppercase().as_str() {
        "MD5" => Some((Algo::Md5, false, "MD5")),
        "MD5-SESS" => Some((Algo::Md5, true, "MD5-sess")),
        "SHA-256" => Some((Algo::Sha256, false, "SHA-256")),
        "SHA-256-SESS" => Some((Algo::Sha256, true, "SHA-256-sess")),
        _ => None,
    }
}

struct Input<'a> {
    user: &'a str,
    pass: &'a str,
    method: &'a str,
    uri: &'a str,
    body: &'a [u8],
    cnonce: &'a str,
    nc: &'a str,
}

struct Computed {
    ha1: String,
    ha2: String,
    response: String,
    qop: Option<&'static str>,
    formulas: [String; 3],
    username: String,
}

fn compute(c: &Challenge, algo: Algo, sess: bool, i: &Input<'_>) -> Computed {
    let l = algo.label();
    let mut ha1 = algo.hash(format!("{}:{}:{}", i.user, c.realm, i.pass).as_bytes());
    let mut f1 = format!("HA1 = {l}({}:{}:•••)", i.user, c.realm);
    if sess {
        ha1 = algo.hash(format!("{ha1}:{}:{}", c.nonce, i.cnonce).as_bytes());
        f1 = format!("HA1 = {l}({l}({}:{}:•••):nonce:cnonce)", i.user, c.realm);
    }
    let qop = if c.qop.iter().any(|q| q == "auth") {
        Some("auth")
    } else if c.qop.iter().any(|q| q == "auth-int") {
        Some("auth-int")
    } else {
        None
    };
    let (ha2, f2) = if qop == Some("auth-int") {
        let hb = algo.hash(i.body);
        (
            algo.hash(format!("{}:{}:{hb}", i.method, i.uri).as_bytes()),
            format!("HA2 = {l}({}:{}:{l}(body))", i.method, i.uri),
        )
    } else {
        (algo.hash(format!("{}:{}", i.method, i.uri).as_bytes()), format!("HA2 = {l}({}:{})", i.method, i.uri))
    };
    let (response, f3) = match qop {
        Some(q) => (
            algo.hash(format!("{ha1}:{}:{}:{}:{q}:{ha2}", c.nonce, i.nc, i.cnonce).as_bytes()),
            format!("response = {l}(HA1:nonce:{}:cnonce:{q}:HA2)", i.nc),
        ),
        None => (algo.hash(format!("{ha1}:{}:{ha2}", c.nonce).as_bytes()), format!("response = {l}(HA1:nonce:HA2)")),
    };
    let username =
        if c.userhash { algo.hash(format!("{}:{}", i.user, c.realm).as_bytes()) } else { i.user.to_string() };
    Computed { ha1, ha2, response, qop, formulas: [f1, f2, f3], username }
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn request_uri(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(u) => match u.query() {
            Some(q) => format!("{}?{q}", u.path()),
            None => u.path().to_string(),
        },
        Err(_) => url.to_string(),
    }
}

fn warn_field(dbg: &mut AuthDebug, field: &str, value: &str, missing: &[String]) {
    if !missing.is_empty() {
        dbg.warnings.push(format!(
            "{field}: variable {} is not defined, sent as literal text",
            missing.iter().map(|m| format!("{{{{{m}}}}}")).collect::<Vec<_>>().join(", ")
        ));
    } else if value.is_empty() {
        dbg.warnings.push(format!("{field} resolved to an empty value"));
    }
}

/// Answers a `WWW-Authenticate: Digest ...` challenge by setting the
/// Authorization header on `p`. Returns false (with an error step in `dbg`)
/// when the challenge cannot be answered.
pub fn respond(cfg: &AuthConfig, p: &mut Prepared, challenge: &str, res: &Res<'_>, dbg: &mut AuthDebug) -> bool {
    let started = std::time::Instant::now();
    let c = match parse_challenge(challenge) {
        Ok(c) => c,
        Err(e) => {
            dbg.steps.push(
                Step::new("challenge", "Read server challenge", StepStatus::Error, e)
                    .hint("The server sent a WWW-Authenticate header knock cannot read. Check it in the response headers; it should look like Digest realm=\"…\", nonce=\"…\", qop=\"auth\".")
                    .data(serde_json::json!({ "raw": challenge })),
            );
            return false;
        }
    };
    dbg.steps.push(
        Step::new(
            "challenge",
            "Read server challenge",
            StepStatus::Ok,
            format!(
                "realm \"{}\", {}, qop {}",
                c.realm,
                c.algorithm.as_deref().unwrap_or("MD5"),
                if c.qop.is_empty() { "none".to_string() } else { c.qop.join("/") }
            ),
        )
        .data(serde_json::json!({
            "raw": challenge,
            "realm": c.realm,
            "nonce": c.nonce,
            "opaque": c.opaque,
            "qop": c.qop,
            "algorithm": c.algorithm,
            "stale": c.stale,
            "userhash": c.userhash,
        }))
        .took(started),
    );

    let wanted = cfg.str("algorithm").unwrap_or("auto");
    let (name, from) = if wanted.is_empty() || wanted.eq_ignore_ascii_case("auto") {
        (c.algorithm.clone().unwrap_or_else(|| "MD5".into()), "challenge")
    } else {
        (wanted.to_string(), "config")
    };
    let Some((algo, sess, canonical)) = algorithm(&name) else {
        dbg.steps.push(
            Step::new("compute", "Compute response", StepStatus::Error, format!("algorithm '{name}' is not supported"))
                .hint(if from == "challenge" {
                    "The server asks for an algorithm knock does not support. Supported are MD5, MD5-sess, SHA-256 and SHA-256-sess; configure the server to offer one of them."
                } else {
                    "Set the algorithm to auto, MD5, MD5-sess, SHA-256 or SHA-256-sess."
                }),
        );
        return false;
    };
    if !c.qop.is_empty() && !c.qop.iter().any(|q| q == "auth" || q == "auth-int") {
        dbg.steps.push(
            Step::new("compute", "Compute response", StepStatus::Error, format!("qop '{}' is not supported", c.qop.join(",")))
                .hint("The server only offers a quality of protection other than auth or auth-int. Configure it to offer qop=\"auth\"."),
        );
        return false;
    }
    if let Some(ca) = &c.algorithm {
        if from == "config" && !ca.eq_ignore_ascii_case(canonical) {
            dbg.warnings.push(format!("server asked for {ca}, answering with {canonical} as configured"));
        }
    }

    let started = std::time::Instant::now();
    let (user, m1) = res("username");
    let (pass, m2) = res("password");
    warn_field(dbg, "username", &user, &m1);
    warn_field(dbg, "password", &pass, &m2);

    let mut raw = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut raw);
    let cnonce = hex::encode(raw);
    let nc = "00000001";
    let uri = request_uri(&p.url);
    let method = p.method.to_ascii_uppercase();
    let body = p.body_bytes().to_vec();
    let out = compute(
        &c,
        algo,
        sess,
        &Input { user: &user, pass: &pass, method: &method, uri: &uri, body: &body, cnonce: &cnonce, nc },
    );

    let mut parts = vec![
        format!("username={}", quote(&out.username)),
        format!("realm={}", quote(&c.realm)),
        format!("nonce={}", quote(&c.nonce)),
        format!("uri={}", quote(&uri)),
        format!("algorithm={canonical}"),
        format!("response={}", quote(&out.response)),
    ];
    if let Some(q) = out.qop {
        parts.push(format!("qop={q}"));
        parts.push(format!("nc={nc}"));
        parts.push(format!("cnonce={}", quote(&cnonce)));
    }
    if let Some(o) = &c.opaque {
        parts.push(format!("opaque={}", quote(o)));
    }
    if c.userhash {
        parts.push("userhash=true".into());
    }
    let value = format!("Digest {}", parts.join(", "));
    p.set_header("Authorization", &value);

    dbg.steps.push(
        Step::new(
            "compute",
            "Compute response",
            StepStatus::Ok,
            format!("{canonical}, qop {}, response {}…", out.qop.unwrap_or("none"), &out.response[..8]),
        )
        .data(serde_json::json!({
            "algorithm": canonical,
            "algorithm_from": from,
            "username": user,
            "uri": uri,
            "method": method,
            "nonce": c.nonce,
            "qop": out.qop,
            "cnonce": out.qop.map(|_| cnonce.clone()),
            "nc": out.qop.map(|_| nc),
            "ha1_formula": out.formulas[0],
            "ha1": out.ha1,
            "ha2_formula": out.formulas[1],
            "ha2": out.ha2,
            "response_formula": out.formulas[2],
            "response": out.response,
        }))
        .took(started),
    );
    dbg.sent.push(Sent { location: "header".into(), name: "Authorization".into(), value });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quoted_values_with_commas() {
        let c = parse_challenge(
            r#"Digest realm="http-auth@example.org", qop="auth, auth-int", algorithm=SHA-256, nonce="7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v", opaque="FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS", stale=FALSE"#,
        )
        .unwrap();
        assert_eq!(c.realm, "http-auth@example.org");
        assert_eq!(c.qop, vec!["auth", "auth-int"]);
        assert_eq!(c.algorithm.as_deref(), Some("SHA-256"));
        assert!(!c.stale);
        assert!(parse_challenge("Basic realm=\"x\"").is_err());
        assert!(parse_challenge("Digest realm=\"x").is_err());
    }

    // RFC 7616 section 3.9.1
    #[test]
    fn rfc7616_example() {
        let c = parse_challenge(
            r#"Digest realm="http-auth@example.org", qop="auth, auth-int", algorithm=MD5, nonce="7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v", opaque="FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS""#,
        )
        .unwrap();
        let input = Input {
            user: "Mufasa",
            pass: "Circle of Life",
            method: "GET",
            uri: "/dir/index.html",
            body: b"",
            cnonce: "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ",
            nc: "00000001",
        };
        let md5 = compute(&c, Algo::Md5, false, &input);
        assert_eq!(md5.response, "8ca523f5e9506fed4657c9700eebdbec");
        let sha = compute(&c, Algo::Sha256, false, &input);
        assert_eq!(sha.response, "753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1");
    }

    // RFC 2617 section 3.5
    #[test]
    fn rfc2617_example() {
        let c = parse_challenge(
            r#"Digest realm="testrealm@host.com", qop="auth,auth-int", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", opaque="5ccc069c403ebaf9f0171e9517f40e41""#,
        )
        .unwrap();
        let out = compute(
            &c,
            Algo::Md5,
            false,
            &Input {
                user: "Mufasa",
                pass: "Circle Of Life",
                method: "GET",
                uri: "/dir/index.html",
                body: b"",
                cnonce: "0a4f113b",
                nc: "00000001",
            },
        );
        assert_eq!(out.response, "6629fae49393a05397450978507c4ef1");
        assert!(!out.formulas.iter().any(|f| f.contains("Circle")));
    }

    #[test]
    fn respond_sets_header() {
        let cfg: AuthConfig =
            serde_json::from_value(serde_json::json!({ "type": "digest", "algorithm": "auto" })).unwrap();
        let mut p = Prepared {
            method: "GET".into(),
            url: "https://example.org/dir/index.html?a=1".into(),
            headers: vec![],
            body: crate::prepare::PreparedBody::None,
            settings: Default::default(),
            missing: vec![],
            cycles: vec![],
        };
        let res = |k: &str| -> (String, Vec<String>) {
            (if k == "username" { "Mufasa".into() } else { "pw".into() }, vec![])
        };
        let mut dbg = AuthDebug::default();
        assert!(respond(&cfg, &mut p, r#"Digest realm="r", nonce="n", qop="auth""#, &res, &mut dbg));
        let h = p.header("Authorization").unwrap();
        assert!(h.starts_with("Digest username=\"Mufasa\""));
        assert!(h.contains("uri=\"/dir/index.html?a=1\"") && h.contains("qop=auth") && h.contains("nc=00000001"));
        assert!(!dbg.failed());

        let mut dbg = AuthDebug::default();
        assert!(!respond(&cfg, &mut p, r#"Digest realm="r", nonce="n", algorithm=SHA-512-256"#, &res, &mut dbg));
        assert!(dbg.failed());
    }
}
