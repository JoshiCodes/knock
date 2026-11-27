//! `curl …` command lines (bash, zsh, cmd.exe) to a request.

use super::{looks_like_json, parse_query, pretty_json, set_url, url_path};
use crate::model::*;
use anyhow::{anyhow, bail, Result};
use base64::Engine;

/// Splits a shell command into words. Understands `'…'`, `"…"`, `$'…'`,
/// backslash escapes and line continuations (`\` and cmd.exe `^`).
pub fn split_shell(cmd: &str) -> Result<Vec<String>> {
    let cmd = if is_cmd_style(cmd) { unescape_cmd(cmd) } else { cmd.to_string() };
    let chars: Vec<char> = cmd.chars().collect();
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut cur));
                    in_word = false;
                }
                i += 1;
            }
            '\\' => {
                match chars.get(i + 1) {
                    Some('\n') => i += 2,
                    Some('\r') if chars.get(i + 2) == Some(&'\n') => i += 3,
                    Some(&n) => {
                        cur.push(n);
                        in_word = true;
                        i += 2;
                    }
                    None => i += 1,
                }
            }
            '\'' => {
                in_word = true;
                let end = chars[i + 1..]
                    .iter()
                    .position(|&ch| ch == '\'')
                    .ok_or_else(|| anyhow!("unterminated single quote in command"))?;
                cur.extend(&chars[i + 1..i + 1 + end]);
                i += end + 2;
            }
            '$' if chars.get(i + 1) == Some(&'\'') => {
                in_word = true;
                i = ansi_c_quoted(&chars, i + 2, &mut cur)?;
            }
            '"' => {
                in_word = true;
                i += 1;
                loop {
                    let Some(&ch) = chars.get(i) else { bail!("unterminated double quote in command") };
                    match ch {
                        '"' => {
                            i += 1;
                            break;
                        }
                        '\\' => match chars.get(i + 1) {
                            Some(&n @ ('"' | '\\' | '$' | '`')) => {
                                cur.push(n);
                                i += 2;
                            }
                            Some('\n') => i += 2,
                            _ => {
                                cur.push('\\');
                                i += 1;
                            }
                        },
                        _ => {
                            cur.push(ch);
                            i += 1;
                        }
                    }
                }
            }
            _ => {
                cur.push(c);
                in_word = true;
                i += 1;
            }
        }
    }
    if in_word {
        words.push(cur);
    }
    Ok(words)
}

/// Body of a `$'…'` word starting at `i`; returns the index after the closing quote.
fn ansi_c_quoted(chars: &[char], mut i: usize, out: &mut String) -> Result<usize> {
    loop {
        let Some(&ch) = chars.get(i) else { bail!("unterminated $'…' quote in command") };
        match ch {
            '\'' => return Ok(i + 1),
            '\\' => {
                let Some(&n) = chars.get(i + 1) else { bail!("unterminated $'…' quote in command") };
                i += 2;
                match n {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    'a' => out.push('\x07'),
                    'b' => out.push('\x08'),
                    'e' | 'E' => out.push('\x1b'),
                    'f' => out.push('\x0c'),
                    'v' => out.push('\x0b'),
                    'x' | 'u' | 'U' => {
                        let max = match n {
                            'x' => 2,
                            'u' => 4,
                            _ => 8,
                        };
                        let hex: String = chars[i..].iter().take(max).take_while(|c| c.is_ascii_hexdigit()).collect();
                        if hex.is_empty() {
                            out.push('\\');
                            out.push(n);
                        } else {
                            i += hex.len();
                            let code = u32::from_str_radix(&hex, 16).unwrap_or(0xfffd);
                            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                        }
                    }
                    '0'..='7' => {
                        let oct: String = std::iter::once(n)
                            .chain(chars[i..].iter().copied().take(2).take_while(|c| ('0'..='7').contains(c)))
                            .collect();
                        i += oct.len() - 1;
                        let code = u32::from_str_radix(&oct, 8).unwrap_or(0);
                        out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                    }
                    other => out.push(other),
                }
            }
            _ => {
                out.push(ch);
                i += 1;
            }
        }
    }
}

fn is_cmd_style(cmd: &str) -> bool {
    cmd.contains("^\n") || cmd.contains("^\r\n") || cmd.contains("^\"")
}

/// cmd.exe: `^` escapes the next character and `^` + newline continues the line.
fn unescape_cmd(cmd: &str) -> String {
    let mut out = String::with_capacity(cmd.len());
    let mut it = cmd.chars().peekable();
    while let Some(c) = it.next() {
        if c != '^' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('\r') => {
                if it.peek() == Some(&'\n') {
                    it.next();
                }
            }
            Some('\n') => {}
            Some(n) => out.push(n),
            None => {}
        }
    }
    out
}

/// Long options that take a value. Everything else is treated as a flag.
const LONG_WITH_VALUE: &[&str] = &[
    "request", "header", "data", "data-raw", "data-binary", "data-ascii", "data-urlencode", "json", "form",
    "form-string", "user", "cookie", "user-agent", "referer", "url", "output", "max-time", "connect-timeout",
    "proxy", "proxy-user", "cert", "key", "cacert", "capath", "cookie-jar", "write-out", "retry", "max-redirs",
    "oauth2-bearer", "aws-sigv4", "resolve", "connect-to", "range", "upload-file", "unix-socket", "config",
    "interface", "local-port", "limit-rate", "pass", "key-type", "cert-type", "ciphers", "dump-header",
    "trace", "trace-ascii", "stderr", "retry-delay", "retry-max-time", "expect100-timeout", "time-cond",
    "request-target", "preproxy", "noproxy", "variable", "url-query", "header-file", "proto", "proto-redir",
];

fn short_takes_value(c: char) -> bool {
    matches!(c, 'X' | 'H' | 'd' | 'u' | 'b' | 'A' | 'e' | 'F' | 'o' | 'm' | 'w' | 'x' | 'T' | 'E' | 'r' | 'c' | 'K' | 'U' | 'Y' | 'y' | 'z' | 'C' | 'D' | 'P' | 'Q' | 't')
}

fn short_to_long(c: char) -> Option<&'static str> {
    Some(match c {
        'X' => "request",
        'H' => "header",
        'd' => "data",
        'u' => "user",
        'b' => "cookie",
        'A' => "user-agent",
        'e' => "referer",
        'F' => "form",
        'm' => "max-time",
        'T' => "upload-file",
        'G' => "get",
        'I' => "head",
        'k' => "insecure",
        'L' => "location",
        _ => return None,
    })
}

enum DataPart {
    /// Sent as is (already in wire form).
    Text(String),
    /// `@file` for -d / --data-binary.
    File { path: String, binary: bool },
}

#[derive(Default)]
struct Parsed {
    method: Option<String>,
    url: Option<String>,
    headers: Vec<KeyValue>,
    data: Vec<DataPart>,
    json: bool,
    form: Vec<MultipartPart>,
    user: Option<String>,
    digest: bool,
    get: bool,
    head: bool,
    upload: Option<String>,
    bearer: Option<String>,
    sigv4: Option<String>,
    settings: RequestSettings,
    notes: Vec<String>,
}

/// Parses a cURL command into a request. Credentials stay literal; call
/// [`super::externalize_secrets`] before saving the request into a collection.
pub fn parse_curl(cmd: &str) -> Result<Request> {
    let words = split_shell(cmd.trim())?;
    let mut it = words.into_iter().peekable();
    match it.next() {
        Some(w) if is_curl_word(&w) => {}
        Some(w) => bail!("expected a curl command, found '{w}'"),
        None => bail!("the command is empty"),
    }
    let mut p = Parsed::default();
    let mut only_urls = false;
    while let Some(w) = it.next() {
        if only_urls || !w.starts_with('-') || w == "-" {
            set_url_once(&mut p, w)?;
            continue;
        }
        if w == "--" {
            only_urls = true;
            continue;
        }
        if let Some(long) = w.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((n, v)) if LONG_WITH_VALUE.contains(&n) => (n.to_string(), Some(v.to_string())),
                _ => (long.to_string(), None),
            };
            let value = if LONG_WITH_VALUE.contains(&name.as_str()) {
                match inline {
                    Some(v) => Some(v),
                    None => Some(it.next().ok_or_else(|| anyhow!("option --{name} needs a value"))?),
                }
            } else {
                None
            };
            apply(&mut p, &name, value)?;
            continue;
        }
        // Short options, possibly combined (`-sSL`) or with an attached value (`-XPOST`).
        let flags: Vec<char> = w[1..].chars().collect();
        let mut j = 0;
        while j < flags.len() {
            let c = flags[j];
            if short_takes_value(c) {
                let rest: String = flags[j + 1..].iter().collect();
                let value = if rest.is_empty() {
                    it.next().ok_or_else(|| anyhow!("option -{c} needs a value"))?
                } else {
                    rest
                };
                if let Some(long) = short_to_long(c) {
                    apply(&mut p, long, Some(value))?;
                }
                break;
            }
            if let Some(long) = short_to_long(c) {
                apply(&mut p, long, None)?;
            }
            j += 1;
        }
    }
    build(p)
}

fn is_curl_word(w: &str) -> bool {
    let base = w.rsplit(['/', '\\']).next().unwrap_or(w).to_ascii_lowercase();
    base == "curl" || base == "curl.exe"
}

fn set_url_once(p: &mut Parsed, url: String) -> Result<()> {
    if p.url.is_none() {
        p.url = Some(url);
    } else {
        p.notes.push(format!("Additional URL ignored: {url}"));
    }
    Ok(())
}

fn apply(p: &mut Parsed, name: &str, value: Option<String>) -> Result<()> {
    let v = value.unwrap_or_default();
    match name {
        "request" => p.method = Some(v.to_uppercase()),
        "url" => set_url_once(p, v)?,
        "header" => {
            if let Some(file) = v.strip_prefix('@') {
                p.notes.push(format!("Headers from file `{file}` were not imported."));
            } else if let Some((n, val)) = v.split_once(':') {
                let val = val.trim();
                // `Name:` with no value removes a header in curl.
                if !val.is_empty() {
                    p.headers.push(KeyValue::new(n.trim(), val));
                }
            } else if let Some(n) = v.strip_suffix(';') {
                p.headers.push(KeyValue::new(n.trim(), ""));
            }
        }
        "data" | "data-ascii" | "data-binary" => {
            if let Some(path) = v.strip_prefix('@') {
                p.data.push(DataPart::File {
                    path: path.to_string(),
                    binary: name == "data-binary",
                });
            } else {
                let text = if name == "data-binary" { v } else { v.replace(['\r', '\n'], "") };
                p.data.push(DataPart::Text(text));
            }
        }
        "data-raw" => p.data.push(DataPart::Text(v)),
        "json" => {
            p.json = true;
            if let Some(path) = v.strip_prefix('@') {
                p.data.push(DataPart::File { path: path.to_string(), binary: true });
            } else {
                p.data.push(DataPart::Text(v));
            }
        }
        "data-urlencode" => p.data.push(urlencode_part(&v, &mut p.notes)),
        "form" | "form-string" => p.form.push(form_part(&v, name == "form-string", &mut p.notes)?),
        "user" => p.user = Some(v),
        "digest" => p.digest = true,
        "basic" => p.digest = false,
        "cookie" => {
            if v.contains('=') {
                p.headers.push(KeyValue::new("Cookie", v));
            } else {
                p.notes.push(format!("Cookies from file `{v}` were not imported."));
            }
        }
        "user-agent" => p.headers.push(KeyValue::new("User-Agent", v)),
        "referer" => p.headers.push(KeyValue::new("Referer", v.trim_end_matches(";auto"))),
        "get" => p.get = true,
        "head" => p.head = true,
        "insecure" => p.settings.verify_tls = false,
        "location" | "location-trusted" => p.settings.follow_redirects = true,
        "max-redirs" => {
            if let Ok(n) = v.trim().parse::<i64>() {
                p.settings.max_redirects = n.clamp(0, u32::MAX as i64) as u32;
            }
        }
        "max-time" => {
            if let Ok(secs) = v.trim().parse::<f64>() {
                if secs > 0.0 {
                    p.settings.timeout_ms = (secs * 1000.0) as u64;
                }
            }
        }
        "http1.1" | "http1.0" => p.settings.http_version = HttpVersion::Http1,
        "http2" | "http2-prior-knowledge" => p.settings.http_version = HttpVersion::Http2,
        "upload-file" => p.upload = Some(v),
        "oauth2-bearer" => p.bearer = Some(v),
        "aws-sigv4" => p.sigv4 = Some(v),
        "url-query" => p.notes.push(format!("--url-query `{v}` was not imported.")),
        _ => {}
    }
    Ok(())
}

/// `--data-urlencode` forms: `content`, `=content`, `name=content`, `@file`, `name@file`.
fn urlencode_part(v: &str, notes: &mut Vec<String>) -> DataPart {
    let enc = |s: &str| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>();
    if let Some((name, content)) = v.split_once('=') {
        return DataPart::Text(if name.is_empty() { enc(content) } else { format!("{name}={}", enc(content)) });
    }
    if let Some((name, file)) = v.split_once('@') {
        notes.push(format!("`--data-urlencode {v}` reads `{file}` when curl runs; the file was not imported."));
        return DataPart::Text(if name.is_empty() { String::new() } else { format!("{name}=") });
    }
    DataPart::Text(enc(v))
}

fn form_part(v: &str, literal: bool, notes: &mut Vec<String>) -> Result<MultipartPart> {
    let (name, rest) = v
        .split_once('=')
        .ok_or_else(|| anyhow!("form field '{v}' must look like name=value"))?;
    let mut part = MultipartPart {
        name: name.to_string(),
        enabled: true,
        ..Default::default()
    };
    if literal {
        part.value = rest.to_string();
        return Ok(part);
    }
    let (main, opts) = split_form_options(rest);
    for opt in opts {
        if let Some(t) = opt.strip_prefix("type=") {
            part.content_type = Some(t.to_string());
        } else if let Some(f) = opt.strip_prefix("filename=") {
            notes.push(format!("Form field `{name}` used filename `{f}`; the file's own name is sent instead."));
        }
    }
    if let Some(path) = main.strip_prefix('@') {
        part.file = Some(path.to_string());
    } else if let Some(path) = main.strip_prefix('<') {
        part.file = Some(path.to_string());
        notes.push(format!("Form field `{name}` read its text from `{path}`; it is sent as a file part."));
    } else {
        part.value = main;
    }
    Ok(part)
}

/// Splits `value;type=x;filename=y`, honouring a quoted value.
fn split_form_options(s: &str) -> (String, Vec<String>) {
    let (main, rest) = if let Some(q) = s.strip_prefix('"') {
        match q.find('"') {
            Some(end) => (q[..end].to_string(), &q[end + 1..]),
            None => (q.to_string(), ""),
        }
    } else {
        match s.find(";type=").or_else(|| s.find(";filename=")).or_else(|| s.find(";headers=")) {
            Some(i) => (s[..i].to_string(), &s[i..]),
            None => (s.to_string(), ""),
        }
    };
    let opts = rest.split(';').map(str::trim).filter(|o| !o.is_empty()).map(str::to_string).collect();
    (main, opts)
}

fn build(p: Parsed) -> Result<Request> {
    let url = p.url.clone().ok_or_else(|| anyhow!("the curl command has no URL"))?;
    let mut req = Request {
        headers: p.headers,
        settings: p.settings,
        auth: Auth::None,
        ..Default::default()
    };
    let mut notes = p.notes;

    // Body
    let has_data = !p.data.is_empty();
    let mut query_extra = Vec::new();
    if !p.form.is_empty() {
        req.body = Body {
            kind: BodyType::Multipart,
            multipart: p.form,
            ..Default::default()
        };
        drop_header(&mut req.headers, "content-type", |v| v.to_ascii_lowercase().starts_with("multipart/form-data"));
    } else if has_data && p.get {
        for d in &p.data {
            match d {
                DataPart::Text(t) => query_extra.extend(parse_query(&format!("?{t}"))),
                DataPart::File { path, .. } => notes.push(format!("Query data from file `{path}` was not imported.")),
            }
        }
    } else if has_data {
        if p.json {
            add_default_header(&mut req.headers, "Content-Type", "application/json");
            add_default_header(&mut req.headers, "Accept", "application/json");
        }
        req.body = data_body(&p.data, &mut req.headers, &mut notes);
    } else if let Some(file) = &p.upload {
        req.body = Body {
            kind: BodyType::Binary,
            file: Some(file.clone()),
            ..Default::default()
        };
    }

    // Method
    let method = p.method.clone().unwrap_or_else(|| {
        if p.head {
            "HEAD".into()
        } else if p.upload.is_some() && !has_data && req.body.kind == BodyType::Binary {
            "PUT".into()
        } else if (has_data && !p.get) || !req.body.multipart.is_empty() {
            "POST".into()
        } else {
            "GET".into()
        }
    });
    req.method = Some(method.clone());

    // Auth
    if let Some(user) = &p.user {
        let (u, pw) = user.split_once(':').unwrap_or((user.as_str(), ""));
        if let Some(sig) = &p.sigv4 {
            // aws:amz:region:service
            let parts: Vec<&str> = sig.split(':').collect();
            req.auth = super::auth(
                "awsv4",
                [
                    ("access_key", u.to_string()),
                    ("secret_key", pw.to_string()),
                    ("region", parts.get(2).unwrap_or(&"").to_string()),
                    ("service", parts.get(3).unwrap_or(&"").to_string()),
                ],
            );
        } else {
            let kind = if p.digest { "digest" } else { "basic" };
            req.auth = super::auth(kind, [("username", u.to_string()), ("password", pw.to_string())]);
        }
    } else if let Some(token) = &p.bearer {
        req.auth = super::auth("bearer", [("token", token.clone())]);
    }
    if let Some(i) = req.headers.iter().position(|h| h.name.eq_ignore_ascii_case("authorization")) {
        if matches!(req.auth, Auth::None) {
            if let Some(a) = auth_from_header(&req.headers[i].value) {
                req.auth = a;
                req.headers.remove(i);
            }
        }
    }

    // URL and query
    let mut rows = parse_query(&url);
    rows.extend(query_extra);
    set_url(&mut req, &url, rows);
    req.name = format!("{method} {}", url_path(&req.url));

    if !notes.is_empty() {
        let list: Vec<String> = notes.iter().map(|n| format!("- {n}")).collect();
        req.docs = Some(format!("Imported from cURL:\n\n{}", list.join("\n")));
    }
    Ok(req)
}

fn data_body(data: &[DataPart], headers: &mut Vec<KeyValue>, notes: &mut Vec<String>) -> Body {
    if let [DataPart::File { path, binary }] = data {
        notes.push(if *binary {
            format!("The body is read from `{path}`.")
        } else {
            format!("The body is read from `{path}`; curl -d strips line breaks from it, knock sends the file as is.")
        });
        let ct = header_value(headers, "content-type");
        drop_header(headers, "content-type", |_| true);
        return Body {
            kind: BodyType::Binary,
            file: Some(path.clone()),
            content_type: ct,
            ..Default::default()
        };
    }
    let mut text = String::new();
    for d in data {
        if !text.is_empty() {
            text.push('&');
        }
        match d {
            DataPart::Text(t) => text.push_str(t),
            DataPart::File { path, .. } => {
                notes.push(format!("Body part `@{path}` reads a file when curl runs; it was kept as text."));
                text.push('@');
                text.push_str(path);
            }
        }
    }
    let ct = header_value(headers, "content-type").map(|c| c.to_ascii_lowercase());
    let is_json_ct = ct.as_deref().is_some_and(|c| c.contains("json"));
    let is_form_ct = ct.as_deref().is_some_and(|c| c.starts_with("application/x-www-form-urlencoded"));
    if is_json_ct || (ct.is_none() && looks_like_json(&text)) {
        drop_header(headers, "content-type", |v| v.eq_ignore_ascii_case("application/json"));
        return Body {
            kind: BodyType::Json,
            content: pretty_json(&text),
            ..Default::default()
        };
    }
    if is_form_ct || (ct.is_none() && looks_like_form(&text)) {
        drop_header(headers, "content-type", |_| is_form_ct);
        return Body {
            kind: BodyType::FormUrlencoded,
            form: parse_query(&format!("?{text}")),
            ..Default::default()
        };
    }
    let content_type = header_value(headers, "content-type").or_else(|| Some("application/x-www-form-urlencoded".into()));
    drop_header(headers, "content-type", |_| true);
    Body {
        kind: BodyType::Raw,
        content: text,
        content_type,
        ..Default::default()
    }
}

fn looks_like_form(s: &str) -> bool {
    !s.is_empty()
        && !s.contains(['\n', ' ', '{', '<'])
        && s.split('&').all(|pair| match pair.split_once('=') {
            Some((n, _)) => !n.is_empty(),
            None => !pair.is_empty(),
        })
}

fn header_value(headers: &[KeyValue], name: &str) -> Option<String> {
    headers.iter().rev().find(|h| h.name.eq_ignore_ascii_case(name)).map(|h| h.value.clone())
}

fn drop_header(headers: &mut Vec<KeyValue>, name: &str, when: impl Fn(&str) -> bool) {
    headers.retain(|h| !(h.name.eq_ignore_ascii_case(name) && when(&h.value)));
}

fn add_default_header(headers: &mut Vec<KeyValue>, name: &str, value: &str) {
    if !headers.iter().any(|h| h.name.eq_ignore_ascii_case(name)) {
        headers.push(KeyValue::new(name, value));
    }
}

/// `Bearer x` and `Basic base64(user:pass)` become auth configs.
pub(crate) fn auth_from_header(value: &str) -> Option<Auth> {
    let (scheme, rest) = value.trim().split_once(' ')?;
    let rest = rest.trim();
    if scheme.eq_ignore_ascii_case("bearer") && !rest.is_empty() {
        return Some(super::auth("bearer", [("token", rest.to_string())]));
    }
    if scheme.eq_ignore_ascii_case("basic") {
        let raw = base64::engine::general_purpose::STANDARD.decode(rest).ok()?;
        let s = String::from_utf8(raw).ok()?;
        let (u, p) = s.split_once(':').unwrap_or((s.as_str(), ""));
        return Some(super::auth("basic", [("username", u.to_string()), ("password", p.to_string())]));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(a: &Auth) -> &AuthConfig {
        match a {
            Auth::Config(c) => c,
            other => panic!("expected auth config, got {other:?}"),
        }
    }

    fn header<'a>(r: &'a Request, n: &str) -> Option<&'a str> {
        r.headers.iter().find(|h| h.name.eq_ignore_ascii_case(n)).map(|h| h.value.as_str())
    }

    #[test]
    fn chrome_bash_copy() {
        let cmd = r#"curl 'https://api.example.com/v1/users?page=2&sort=name' \
  -H 'accept: application/json, text/plain, */*' \
  -H 'accept-language: de-DE,de;q=0.9,en;q=0.8' \
  -H 'authorization: Bearer eyJhbGciOiJIUzI1NiJ9.e30.abc' \
  -H 'cache-control: no-cache' \
  -H 'origin: https://app.example.com' \
  -H 'referer: https://app.example.com/' \
  -H 'sec-ch-ua: "Chromium";v="124", "Google Chrome";v="124"' \
  -H 'sec-fetch-mode: cors' \
  -H 'user-agent: Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36' \
  --compressed"#;
        let r = parse_curl(cmd).unwrap();
        assert_eq!(r.method(), "GET");
        assert_eq!(r.name, "GET /v1/users");
        assert_eq!(r.url, "https://api.example.com/v1/users?page=2&sort=name");
        assert_eq!(r.params.query.len(), 2);
        assert_eq!(r.params.query[1].value, "name");
        assert_eq!(cfg(&r.auth).str("token"), Some("eyJhbGciOiJIUzI1NiJ9.e30.abc"));
        assert!(header(&r, "authorization").is_none());
        assert_eq!(header(&r, "sec-ch-ua"), Some(r#""Chromium";v="124", "Google Chrome";v="124""#));
        assert_eq!(r.headers.len(), 8);
    }

    #[test]
    fn chrome_ansi_c_quoted_json_post() {
        let cmd = "curl 'https://api.example.com/graphql' \\\n  -H 'content-type: application/json' \\\n  --data-raw $'{\"query\":\"query { me { name } }\",\"note\":\"it\\'s \\u00e4\\\\n\"}'";
        let r = parse_curl(cmd).unwrap();
        assert_eq!(r.method(), "POST");
        assert_eq!(r.body.kind, BodyType::Json);
        let v: serde_json::Value = serde_json::from_str(&r.body.content).unwrap();
        assert_eq!(v["note"], "it's ä\n");
        assert!(r.body.content.contains("\n  \"query\""), "pretty printed: {}", r.body.content);
        assert!(header(&r, "content-type").is_none());
    }

    #[test]
    fn firefox_copy() {
        let cmd = r#"curl 'https://shop.example.org/cart/add' -X POST -H 'User-Agent: Mozilla/5.0 (X11; Linux x86_64; rv:126.0) Gecko/20100101 Firefox/126.0' -H 'Accept: */*' -H 'Content-Type: application/x-www-form-urlencoded; charset=UTF-8' -H 'Cookie: session=abc123; theme=dark' -H 'Connection: keep-alive' --data-raw 'product_id=42&qty=3&note=gift+wrap%21'"#;
        let r = parse_curl(cmd).unwrap();
        assert_eq!(r.method(), "POST");
        assert_eq!(r.body.kind, BodyType::FormUrlencoded);
        assert_eq!(r.body.form.len(), 3);
        assert_eq!(r.body.form[2].value, "gift wrap!");
        assert!(header(&r, "content-type").is_none());
        assert_eq!(header(&r, "cookie"), Some("session=abc123; theme=dark"));
    }

    #[test]
    fn multipart_upload() {
        let cmd = r#"curl -X POST https://upload.example.com/files \
  -F "title=Quarterly report" \
  -F 'file=@/home/me/report.pdf;type=application/pdf' \
  -F meta='{"a":1}' \
  -H "X-Trace: 1""#;
        let r = parse_curl(cmd).unwrap();
        assert_eq!(r.body.kind, BodyType::Multipart);
        let parts = &r.body.multipart;
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0].value, "Quarterly report");
        assert_eq!(parts[1].file.as_deref(), Some("/home/me/report.pdf"));
        assert_eq!(parts[1].content_type.as_deref(), Some("application/pdf"));
        assert_eq!(parts[2].value, r#"{"a":1}"#);
    }

    #[test]
    fn basic_user_and_flags() {
        let r = parse_curl("curl -sSLk -u admin:s3cr:et https://intranet.local:8443/status --max-time 5").unwrap();
        let c = cfg(&r.auth);
        assert_eq!(c.kind, "basic");
        assert_eq!(c.str("username"), Some("admin"));
        assert_eq!(c.str("password"), Some("s3cr:et"));
        assert!(!r.settings.verify_tls);
        assert!(r.settings.follow_redirects);
        assert_eq!(r.settings.timeout_ms, 5000);
        assert_eq!(r.name, "GET /status");
    }

    #[test]
    fn json_flag() {
        let r = parse_curl(r#"curl --json '{"name":"knock","tags":["a","b"]}' https://api.example.com/items"#).unwrap();
        assert_eq!(r.method(), "POST");
        assert_eq!(r.body.kind, BodyType::Json);
        assert!(r.body.content.contains("\"tags\": ["));
        assert_eq!(header(&r, "accept"), Some("application/json"));
    }

    #[test]
    fn basic_header_and_get_data() {
        let r = parse_curl(
            "curl -G https://api.example.com/search -d q=rust+lang --data-urlencode 'filter=a b&c' -H 'Authorization: Basic dXNlcjpwYXNz'",
        )
        .unwrap();
        assert_eq!(r.method(), "GET");
        assert_eq!(r.body.kind, BodyType::None);
        assert_eq!(r.params.query.len(), 2);
        assert_eq!(r.params.query[0].value, "rust lang");
        assert_eq!(r.params.query[1].value, "a b&c");
        assert_eq!(r.url, "https://api.example.com/search?q=rust%20lang&filter=a%20b%26c");
        let c = cfg(&r.auth);
        assert_eq!((c.str("username"), c.str("password")), (Some("user"), Some("pass")));
    }

    #[test]
    fn windows_cmd_copy() {
        let cmd = "curl ^\"https://api.example.com/v1/orders^\" ^\r\n  -H ^\"accept: application/json^\" ^\r\n  -H ^\"content-type: application/json^\" ^\r\n  --data-raw ^\"^{^\\^\"id^\\^\":7^}^\"";
        let r = parse_curl(cmd).unwrap();
        assert_eq!(r.url, "https://api.example.com/v1/orders");
        assert_eq!(r.method(), "POST");
        assert_eq!(r.body.kind, BodyType::Json);
        assert!(r.body.content.contains("\"id\": 7"));
    }

    #[test]
    fn multiple_data_joined_and_raw_text() {
        let r = parse_curl("curl https://x.example/a -d a=1 -d b=2").unwrap();
        assert_eq!(r.body.kind, BodyType::FormUrlencoded);
        assert_eq!(r.body.form.len(), 2);

        let r = parse_curl("curl -X PUT https://x.example/a -H 'Content-Type: text/xml' -d '<a>1</a>'").unwrap();
        assert_eq!(r.method(), "PUT");
        assert_eq!(r.body.kind, BodyType::Raw);
        assert_eq!(r.body.content_type.as_deref(), Some("text/xml"));
        assert_eq!(r.body.content, "<a>1</a>");
    }

    #[test]
    fn head_cookie_agent_referer_and_file_body() {
        let r = parse_curl("curl -I --url https://x.example/ -b 'a=1' -A 'knock/1' -e https://ref.example").unwrap();
        assert_eq!(r.method(), "HEAD");
        assert_eq!(header(&r, "cookie"), Some("a=1"));
        assert_eq!(header(&r, "user-agent"), Some("knock/1"));
        assert_eq!(header(&r, "referer"), Some("https://ref.example"));

        let r = parse_curl("curl https://x.example/up --data-binary @payload.json -H 'Content-Type: application/json'").unwrap();
        assert_eq!(r.body.kind, BodyType::Binary);
        assert_eq!(r.body.file.as_deref(), Some("payload.json"));
        assert!(r.docs.unwrap().contains("payload.json"));
    }

    #[test]
    fn errors_are_clear() {
        assert!(parse_curl("wget https://x").unwrap_err().to_string().contains("expected a curl command"));
        assert!(parse_curl("curl -H 'a: b'").unwrap_err().to_string().contains("no URL"));
        assert!(parse_curl("curl 'https://x").unwrap_err().to_string().contains("unterminated"));
    }
}
