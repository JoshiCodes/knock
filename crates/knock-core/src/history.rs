//! Turning a history snapshot back into a request file.
//!
//! Snapshots are stored with secret values replaced by [`MASK`]. A saved
//! request must never carry that placeholder: rows that contain it are
//! dropped, masked auth falls back to `inherit`, and masked spots in free text
//! become `{{masked}}` so the request shows a missing variable instead of
//! sending dots.

use crate::model::*;
use crate::vars::MASK;

pub const MASKED_VAR: &str = "{{masked}}";

fn masked(s: &str) -> bool {
    s.contains(MASK)
}

fn unmask(s: &str) -> String {
    s.replace(MASK, MASKED_VAR)
}

/// Builds the request to save from a history snapshot. `url_template` is the
/// URL as written (with `{{variables}}`); entries recorded before it was kept
/// only have the sent URL, so then the query rows are taken from that.
pub fn request_from_snapshot(snap: &Request, url_template: Option<&str>, name: &str) -> Request {
    let mut r = snap.clone();
    if !name.trim().is_empty() {
        r.name = name.trim().to_string();
    }
    match url_template.filter(|u| !u.trim().is_empty()) {
        Some(u) => r.url = u.to_string(),
        None => {
            // Path params are already filled into the sent URL.
            r.params.path.clear();
            r.params.query = query_rows(&r.url);
        }
    }
    r.url = scrub_url(&r.url);
    r.params.query.retain(|kv| !masked(&kv.name) && !masked(&kv.value));
    r.params.path.retain(|_, v| !masked(v));
    r.headers.retain(|h| !masked(&h.name) && !masked(&h.value));
    if masked(&serde_json::to_string(&r.auth).unwrap_or_default()) {
        r.auth = Auth::Inherit;
    }
    r.body.content = unmask(&r.body.content);
    r.body.form.retain(|kv| !masked(&kv.name) && !masked(&kv.value));
    r.body.multipart.retain(|p| !masked(&p.name) && !masked(&p.value));
    if let Some(g) = r.graphql.as_mut() {
        g.query = unmask(&g.query);
        g.variables = unmask(&g.variables);
    }
    if let Some(w) = r.ws.as_mut() {
        for m in &mut w.messages {
            m.content = unmask(&m.content);
        }
    }
    r.vars.retain(|_, v| !masked(v));
    r.extra.retain(|_, v| !masked(&serde_yaml_ng::to_string(v).unwrap_or_default()));
    r
}

/// Drops query pairs with a masked value; anything else masked becomes `{{masked}}`.
fn scrub_url(url: &str) -> String {
    if !masked(url) {
        return url.to_string();
    }
    let (rest, frag) = match url.split_once('#') {
        Some((a, b)) => (a, Some(b)),
        None => (url, None),
    };
    let mut out = match rest.split_once('?') {
        Some((base, qs)) => {
            let kept: Vec<&str> = qs.split('&').filter(|p| !p.is_empty() && !masked(p)).collect();
            if kept.is_empty() {
                base.to_string()
            } else {
                format!("{base}?{}", kept.join("&"))
            }
        }
        None => rest.to_string(),
    };
    if let Some(f) = frag {
        out.push('#');
        out.push_str(f);
    }
    unmask(&out)
}

fn query_rows(url: &str) -> Vec<KeyValue> {
    let Some((_, qs)) = url.split_once('?') else { return Vec::new() };
    let qs = qs.split('#').next().unwrap_or("");
    url::form_urlencoded::parse(qs.as_bytes())
        .map(|(k, v)| KeyValue::new(k, v))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> Request {
        let mut r = Request::default();
        r.name = "Login".into();
        r.method = Some("POST".into());
        r.url = format!("https://api.example.com/login?remember=true&key={MASK}");
        r.params.query = vec![KeyValue::new("remember", "true"), KeyValue::new("key", "{{secret.key}}")];
        r.headers = vec![
            KeyValue::new("Accept", "application/json"),
            KeyValue::new("X-Api-Key", MASK),
            KeyValue::new("X-Env", "{{env}}"),
        ];
        r.body = Body { kind: BodyType::Json, content: format!("{{\"pw\": \"{MASK}\", \"u\": \"{{{{user}}}}\"}}"), ..Default::default() };
        r
    }

    #[test]
    fn keeps_the_url_as_written() {
        let r = request_from_snapshot(&snapshot(), Some("{{BASE}}/login?remember=true&key={{secret.key}}"), "Log in");
        assert_eq!(r.name, "Log in");
        assert_eq!(r.method(), "POST");
        assert_eq!(r.url, "{{BASE}}/login?remember=true&key={{secret.key}}");
        assert_eq!(r.params.query.len(), 2);
        assert_eq!(r.headers.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), ["Accept", "X-Env"]);
        assert_eq!(r.body.content, "{\"pw\": \"{{masked}}\", \"u\": \"{{user}}\"}");
    }

    #[test]
    fn falls_back_to_the_sent_url_without_secrets() {
        let mut snap = snapshot();
        snap.params.path.insert("id".into(), "7".into());
        let r = request_from_snapshot(&snap, None, "");
        assert_eq!(r.name, "Login");
        assert_eq!(r.url, "https://api.example.com/login?remember=true");
        assert_eq!(r.params.query, vec![KeyValue::new("remember", "true")]);
        assert!(r.params.path.is_empty());
        let yaml = serde_yaml_ng::to_string(&r).unwrap();
        assert!(!yaml.contains(MASK), "{yaml}");
    }

    #[test]
    fn masked_auth_inherits() {
        let mut snap = snapshot();
        let mut cfg = AuthConfig { kind: "bearer".into(), ..Default::default() };
        cfg.fields.insert("token".into(), serde_json::Value::String(MASK.into()));
        snap.auth = Auth::Config(cfg.clone());
        assert!(request_from_snapshot(&snap, None, "x").auth.is_inherit());

        cfg.fields.insert("token".into(), serde_json::Value::String("{{secret.token}}".into()));
        snap.auth = Auth::Config(cfg.clone());
        assert_eq!(request_from_snapshot(&snap, None, "x").auth, Auth::Config(cfg));
    }

    #[test]
    fn masked_path_and_fragment() {
        assert_eq!(scrub_url(&format!("https://h/u/{MASK}/x?a={MASK}#top")), "https://h/u/{{masked}}/x#top");
        assert_eq!(scrub_url("https://h/x?a=1"), "https://h/x?a=1");
    }

    #[test]
    fn graphql_snapshot() {
        let mut snap = Request::default();
        snap.kind = RequestKind::Graphql;
        snap.method = Some("POST".into());
        snap.url = "{{BASE}}/graphql".into();
        snap.graphql = Some(GraphqlSpec { query: "query { me { id } }".into(), variables: format!("{{\"t\": \"{MASK}\"}}"), operation_name: None });
        let r = request_from_snapshot(&snap, Some("{{BASE}}/graphql"), "Me");
        let g = r.graphql.unwrap();
        assert_eq!(g.query, "query { me { id } }");
        assert_eq!(g.variables, "{\"t\": \"{{masked}}\"}");
    }
}
