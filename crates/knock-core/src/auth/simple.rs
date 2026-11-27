use super::{AuthDebug, Sent, Step, StepStatus};
use crate::model::AuthConfig;
use crate::prepare::Prepared;
use base64::Engine;

type Res<'a> = dyn Fn(&str) -> (String, Vec<String>) + 'a;

fn check(dbg: &mut AuthDebug, field: &str, value: &str, missing: &[String]) {
    if !missing.is_empty() {
        dbg.warnings.push(format!(
            "{field}: variable {} is not defined, sent as literal text",
            missing.iter().map(|m| format!("{{{{{m}}}}}")).collect::<Vec<_>>().join(", ")
        ));
    } else if value.is_empty() {
        dbg.warnings.push(format!("{field} resolved to an empty value"));
    }
}

pub(super) fn basic(cfg: &AuthConfig, p: &mut Prepared, res: &Res<'_>, dbg: &mut AuthDebug) {
    let (user, m1) = res("username");
    let (pass, m2) = res("password");
    check(dbg, "username", &user, &m1);
    check(dbg, "password", &pass, &m2);
    let _ = cfg;
    let encoded = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
    let value = format!("Basic {encoded}");
    p.set_header("Authorization", &value);
    dbg.steps.push(
        Step::new("encode", "Encode credentials", StepStatus::Ok, format!("base64(\"{user}:•••\")"))
            .data(serde_json::json!({ "username": user, "encoded": encoded })),
    );
    dbg.sent.push(Sent { location: "header".into(), name: "Authorization".into(), value });
}

pub(super) fn bearer(cfg: &AuthConfig, p: &mut Prepared, res: &Res<'_>, dbg: &mut AuthDebug) {
    let (token, m) = res("token");
    check(dbg, "token", &token, &m);
    let prefix = cfg.str("prefix").unwrap_or("Bearer");
    let value = if prefix.is_empty() { token.clone() } else { format!("{prefix} {token}") };
    p.set_header("Authorization", &value);
    dbg.steps.push(Step::new("attach", "Attach token", StepStatus::Ok, format!("Authorization: {prefix} …")));
    dbg.sent.push(Sent { location: "header".into(), name: "Authorization".into(), value });
}

pub(super) fn apikey(cfg: &AuthConfig, p: &mut Prepared, res: &Res<'_>, dbg: &mut AuthDebug) {
    let (key, m1) = res("key");
    let (value, m2) = res("value");
    check(dbg, "key", &key, &m1);
    check(dbg, "value", &value, &m2);
    let location = cfg.str("in").unwrap_or("header").to_string();
    match location.as_str() {
        "query" => {
            if let Err(e) = p.add_query(&key, &value) {
                dbg.steps.push(Step::new("attach", "Attach key", StepStatus::Error, e.to_string()));
                return;
            }
        }
        "cookie" => {
            let existing = p.header("Cookie").map(str::to_string);
            let c = format!("{key}={value}");
            p.set_header("Cookie", existing.map(|e| format!("{e}; {c}")).unwrap_or(c));
        }
        _ => p.set_header(&key, &value),
    }
    dbg.steps.push(Step::new("attach", "Attach key", StepStatus::Ok, format!("{key} as {location}")));
    dbg.sent.push(Sent { location, name: key, value });
}

/// Attaches an OAuth token the way the config asks for (header, query or body
/// field; access or id token is chosen by the host).
pub(crate) fn attach_token(cfg: &AuthConfig, p: &mut Prepared, token: &str, dbg: &mut AuthDebug) {
    let place = cfg.str("token_placement").unwrap_or("header");
    let name = cfg.str("token_name").filter(|s| !s.is_empty());
    match place {
        "query" => {
            let n = name.unwrap_or("access_token");
            if let Err(e) = p.add_query(n, token) {
                dbg.steps.push(Step::new("attach", "Attach token", StepStatus::Error, e.to_string()));
                return;
            }
            dbg.sent.push(Sent { location: "query".into(), name: n.into(), value: token.into() });
        }
        "body" => {
            let n = name.unwrap_or("access_token");
            let mut body = String::from_utf8_lossy(p.body_bytes()).into_owned();
            if !body.is_empty() {
                body.push('&');
            }
            body.push_str(&url::form_urlencoded::Serializer::new(String::new()).append_pair(n, token).finish());
            p.body = crate::prepare::PreparedBody::Bytes { preview: body.clone(), data: body.into_bytes() };
            dbg.sent.push(Sent { location: "body".into(), name: n.into(), value: token.into() });
        }
        _ => {
            let prefix = cfg.str("token_prefix").unwrap_or("Bearer");
            let header = name.unwrap_or("Authorization");
            let value = if prefix.is_empty() { token.to_string() } else { format!("{prefix} {token}") };
            p.set_header(header, &value);
            dbg.sent.push(Sent { location: "header".into(), name: header.into(), value });
        }
    }
    dbg.steps.push(Step::new("attach", "Attach token to request", StepStatus::Ok, format!("as {place}")));
}
