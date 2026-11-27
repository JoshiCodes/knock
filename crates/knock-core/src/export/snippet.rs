//! Code snippets for a fully resolved request.

use crate::prepare::{Prepared, PreparedBody, PreparedPart};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt::Write as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Lang {
    Curl,
    Fetch,
    PythonRequests,
    PythonHttpx,
    Httpie,
    Go,
    #[serde(rename = "powershell")]
    PowerShell,
}

/// Placeholder file name for bodies that are not valid UTF-8.
const BINARY_FILE: &str = "body.bin";
const DEFAULT_TIMEOUT_MS: u64 = 30_000;

pub fn snippet(p: &Prepared, lang: Lang) -> String {
    let payload = Payload::of(p);
    match lang {
        Lang::Curl => curl(p, &payload),
        Lang::Fetch => fetch(p, &payload),
        Lang::PythonRequests => python(p, &payload, false),
        Lang::PythonHttpx => python(p, &payload, true),
        Lang::Httpie => httpie(p, &payload),
        Lang::Go => go(p, &payload),
        Lang::PowerShell => powershell(p, &payload),
    }
}

enum Payload<'a> {
    None,
    Json(Value, String),
    Form(Vec<(String, String)>, String),
    Text(String),
    Binary,
    Multipart(&'a [PreparedPart]),
}

impl<'a> Payload<'a> {
    fn of(p: &'a Prepared) -> Self {
        match &p.body {
            PreparedBody::None => Payload::None,
            PreparedBody::Multipart { parts } => Payload::Multipart(parts),
            PreparedBody::Bytes { data, .. } if data.is_empty() => Payload::None,
            PreparedBody::Bytes { data, .. } => {
                let Ok(text) = std::str::from_utf8(data) else { return Payload::Binary };
                let ct = p.header("content-type").unwrap_or("").to_ascii_lowercase();
                if ct.contains("json") {
                    if let Ok(v) = serde_json::from_str::<Value>(text) {
                        return Payload::Json(v, text.to_string());
                    }
                }
                if ct.starts_with("application/x-www-form-urlencoded") {
                    let pairs = url::form_urlencoded::parse(text.as_bytes()).into_owned().collect();
                    return Payload::Form(pairs, text.to_string());
                }
                Payload::Text(text.to_string())
            }
        }
    }

    fn is_some(&self) -> bool {
        !matches!(self, Payload::None)
    }
}

/// Header list with repeated names folded into one value (for languages that use maps).
fn merged_headers(p: &Prepared, skip: &[&str]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (k, v) in &p.headers {
        if skip.iter().any(|s| k.eq_ignore_ascii_case(s)) {
            continue;
        }
        match out.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(k)) {
            Some((_, existing)) => {
                existing.push_str(if k.eq_ignore_ascii_case("cookie") { "; " } else { ", " });
                existing.push_str(v);
            }
            None => out.push((k.clone(), v.clone())),
        }
    }
    out
}

fn file_name(part: &PreparedPart) -> String {
    part.file
        .as_ref()
        .and_then(|f| f.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| part.name.clone())
}

fn file_path(part: &PreparedPart) -> String {
    part.file.as_ref().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Double-quoted string literal. JSON escaping is valid in JS, Python and Go.
fn dq(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| format!("\"{s}\""))
}

/// POSIX shell single quoting.
fn sq(s: &str) -> String {
    let safe = !s.is_empty()
        && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:=@,+%".contains(c));
    if safe {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

/// Indents every line but the first.
fn indent_tail(s: &str, pad: &str) -> String {
    s.lines().collect::<Vec<_>>().join(&format!("\n{pad}"))
}

fn shell_lines(args: Vec<String>) -> String {
    let mut out = String::new();
    for (i, a) in args.iter().enumerate() {
        if i == 0 {
            out.push_str(a);
        } else if i == 1 {
            out.push(' ');
            out.push_str(a);
        } else {
            out.push_str(" \\\n  ");
            out.push_str(a);
        }
    }
    out
}

// ---------------------------------------------------------------- curl

fn curl(p: &Prepared, body: &Payload) -> String {
    let mut args = vec!["curl".to_string()];
    let has_body = body.is_some();
    let mut first = String::new();
    match p.method.as_str() {
        "HEAD" => first.push_str("--head "),
        "GET" if !has_body => {}
        "POST" if has_body => {}
        m => {
            let _ = write!(first, "-X {} ", sq(m));
        }
    }
    first.push_str(&sq(&p.url));
    args.push(first);
    for (k, v) in &p.headers {
        args.push(if v.is_empty() { format!("-H {}", sq(&format!("{k};"))) } else { format!("-H {}", sq(&format!("{k}: {v}"))) });
    }
    match body {
        Payload::None => {}
        Payload::Json(_, text) | Payload::Form(_, text) | Payload::Text(text) => args.push(format!("--data-raw {}", sq(text))),
        Payload::Binary => args.push(format!("--data-binary @{BINARY_FILE}")),
        Payload::Multipart(parts) => {
            for part in parts.iter() {
                if part.file.is_some() {
                    let path = file_path(part);
                    let path = if path.contains([';', ',', '"']) {
                        format!("\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\""))
                    } else {
                        path
                    };
                    let mut spec = format!("{}=@{path}", part.name);
                    if let Some(ct) = &part.content_type {
                        let _ = write!(spec, ";type={ct}");
                    }
                    args.push(format!("-F {}", sq(&spec)));
                } else {
                    let value = part.value.clone().unwrap_or_default();
                    match &part.content_type {
                        Some(ct) => args.push(format!(
                            "-F {}",
                            sq(&format!("{}=\"{}\";type={ct}", part.name, value.replace('\\', "\\\\").replace('"', "\\\"")))
                        )),
                        None => args.push(format!("--form-string {}", sq(&format!("{}={value}", part.name)))),
                    }
                }
            }
        }
    }
    if p.settings.follow_redirects {
        args.push("-L".into());
    }
    if !p.settings.verify_tls {
        args.push("-k".into());
    }
    if p.settings.timeout_ms != DEFAULT_TIMEOUT_MS && p.settings.timeout_ms > 0 {
        args.push(format!("--max-time {}", secs(p.settings.timeout_ms)));
    }
    shell_lines(args)
}

fn secs(ms: u64) -> String {
    if ms.is_multiple_of(1000) {
        (ms / 1000).to_string()
    } else {
        format!("{:.3}", ms as f64 / 1000.0).trim_end_matches('0').to_string()
    }
}

// ---------------------------------------------------------------- fetch

fn fetch(p: &Prepared, body: &Payload) -> String {
    let mut pre = String::new();
    let mut opts: Vec<String> = Vec::new();
    if p.method != "GET" {
        opts.push(format!("method: {}", dq(&p.method)));
    }
    let headers = merged_headers(p, &[]);
    if !headers.is_empty() {
        let mut h = String::from("headers: {\n");
        for (k, v) in &headers {
            let _ = writeln!(h, "    {}: {},", dq(k), dq(v));
        }
        h.push_str("  }");
        opts.push(h);
    }
    let needs_fs = matches!(body, Payload::Binary)
        || matches!(body, Payload::Multipart(parts) if parts.iter().any(|x| x.file.is_some()));
    match body {
        Payload::None => {}
        Payload::Json(v, _) => {
            let pretty = serde_json::to_string_pretty(v).unwrap_or_default();
            opts.push(format!("body: JSON.stringify({})", indent_tail(&pretty, "  ")));
        }
        Payload::Form(pairs, text) => {
            let unique = pairs.iter().all(|(k, _)| pairs.iter().filter(|(n, _)| n == k).count() == 1);
            if pairs.is_empty() {
                opts.push(format!("body: {}", dq(text)));
            } else if unique {
                let fields: Vec<String> = pairs.iter().map(|(k, v)| format!("    {}: {},", dq(k), dq(v))).collect();
                opts.push(format!("body: new URLSearchParams({{\n{}\n  }})", fields.join("\n")));
            } else {
                let fields: Vec<String> = pairs.iter().map(|(k, v)| format!("    [{}, {}],", dq(k), dq(v))).collect();
                opts.push(format!("body: new URLSearchParams([\n{}\n  ])", fields.join("\n")));
            }
        }
        Payload::Text(t) => opts.push(format!("body: {}", dq(t))),
        Payload::Binary => opts.push(format!("body: await readFile({})", dq(BINARY_FILE))),
        Payload::Multipart(parts) => {
            pre.push_str("const form = new FormData();\n");
            for part in parts.iter() {
                if part.file.is_some() {
                    let blob_opts = part.content_type.as_ref().map(|ct| format!(", {{ type: {} }}", dq(ct))).unwrap_or_default();
                    let _ = writeln!(
                        pre,
                        "form.append({}, new Blob([await readFile({})]{blob_opts}), {});",
                        dq(&part.name),
                        dq(&file_path(part)),
                        dq(&file_name(part))
                    );
                } else {
                    let _ = writeln!(pre, "form.append({}, {});", dq(&part.name), dq(part.value.as_deref().unwrap_or("")));
                }
            }
            pre.push('\n');
            opts.push("body: form".into());
        }
    }
    if !p.settings.follow_redirects {
        opts.push("redirect: \"manual\"".into());
    }
    if p.settings.timeout_ms > 0 {
        opts.push(format!("signal: AbortSignal.timeout({})", p.settings.timeout_ms));
    }

    let mut out = String::new();
    if needs_fs {
        out.push_str("import { readFile } from \"node:fs/promises\";\n\n");
    }
    if !p.settings.verify_tls {
        out.push_str("// TLS certificate checks are off for this request; in Node set NODE_TLS_REJECT_UNAUTHORIZED=0.\n");
    }
    out.push_str(&pre);
    if opts.is_empty() {
        let _ = writeln!(out, "const response = await fetch({});", dq(&p.url));
    } else {
        let _ = writeln!(out, "const response = await fetch({}, {{", dq(&p.url));
        for o in &opts {
            let _ = writeln!(out, "  {o},");
        }
        out.push_str("});\n");
    }
    out.push_str("\nconsole.log(response.status);\nconsole.log(await response.text());\n");
    out
}

// ---------------------------------------------------------------- python

/// JSON value as a Python literal.
fn py_value(v: &Value, level: usize) -> String {
    let pad = "    ".repeat(level + 1);
    let close = "    ".repeat(level);
    match v {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => dq(s),
        Value::Array(a) if a.is_empty() => "[]".into(),
        Value::Object(o) if o.is_empty() => "{}".into(),
        Value::Array(a) => {
            let items: Vec<String> = a.iter().map(|x| format!("{pad}{},", py_value(x, level + 1))).collect();
            format!("[\n{}\n{close}]", items.join("\n"))
        }
        Value::Object(o) => {
            let items: Vec<String> = o.iter().map(|(k, x)| format!("{pad}{}: {},", dq(k), py_value(x, level + 1))).collect();
            format!("{{\n{}\n{close}}}", items.join("\n"))
        }
    }
}

/// Pairs as a Python dict; repeated names become lists.
fn py_dict(pairs: &[(String, String)]) -> String {
    let mut grouped: Vec<(String, Vec<String>)> = Vec::new();
    for (k, v) in pairs {
        match grouped.iter_mut().find(|(n, _)| n == k) {
            Some((_, vs)) => vs.push(v.clone()),
            None => grouped.push((k.clone(), vec![v.clone()])),
        }
    }
    if grouped.is_empty() {
        return "{}".into();
    }
    let mut out = String::from("{\n");
    for (k, vs) in grouped {
        let value = if vs.len() == 1 {
            dq(&vs[0])
        } else {
            format!("[{}]", vs.iter().map(|v| dq(v)).collect::<Vec<_>>().join(", "))
        };
        let _ = writeln!(out, "    {}: {value},", dq(&k));
    }
    out.push('}');
    out
}

fn python(p: &Prepared, body: &Payload, httpx: bool) -> String {
    let lib = if httpx { "httpx" } else { "requests" };
    let mut out = format!("import {lib}\n\nurl = {}\n", dq(&p.url));
    let mut kwargs: Vec<String> = Vec::new();

    let headers = merged_headers(p, &[]);
    if !headers.is_empty() {
        let pairs: Vec<(String, String)> = headers;
        let _ = write!(out, "\nheaders = {}\n", py_dict(&pairs));
        kwargs.push("headers=headers".into());
    }
    match body {
        Payload::None => {}
        Payload::Json(v, _) => {
            let _ = write!(out, "\npayload = {}\n", py_value(v, 0));
            kwargs.push("json=payload".into());
        }
        Payload::Form(pairs, _) => {
            let _ = write!(out, "\ndata = {}\n", py_dict(pairs));
            kwargs.push("data=data".into());
        }
        Payload::Text(t) => {
            let _ = write!(out, "\npayload = {}\n", dq(t));
            kwargs.push(if httpx { "content=payload" } else { "data=payload" }.into());
        }
        Payload::Binary => {
            let _ = write!(out, "\nwith open({}, \"rb\") as f:\n    payload = f.read()\n", dq(BINARY_FILE));
            kwargs.push(if httpx { "content=payload" } else { "data=payload" }.into());
        }
        Payload::Multipart(parts) => {
            let fields: Vec<(String, String)> = parts
                .iter()
                .filter(|x| x.file.is_none())
                .map(|x| (x.name.clone(), x.value.clone().unwrap_or_default()))
                .collect();
            if !fields.is_empty() {
                let _ = write!(out, "\ndata = {}\n", py_dict(&fields));
                kwargs.push("data=data".into());
            }
            let files: Vec<&PreparedPart> = parts.iter().filter(|x| x.file.is_some()).collect();
            if !files.is_empty() {
                out.push_str("\nfiles = [\n");
                for f in files {
                    let ct = f.content_type.as_ref().map(|c| format!(", {}", dq(c))).unwrap_or_default();
                    let _ = writeln!(
                        out,
                        "    ({}, ({}, open({}, \"rb\"){ct})),",
                        dq(&f.name),
                        dq(&file_name(f)),
                        dq(&file_path(f))
                    );
                }
                out.push_str("]\n");
                kwargs.push("files=files".into());
            }
        }
    }
    if !p.settings.verify_tls {
        kwargs.push("verify=False".into());
    }
    if httpx && p.settings.follow_redirects {
        kwargs.push("follow_redirects=True".into());
    } else if !httpx && !p.settings.follow_redirects {
        kwargs.push("allow_redirects=False".into());
    }
    if p.settings.timeout_ms > 0 {
        kwargs.push(format!("timeout={}", secs(p.settings.timeout_ms)));
    }

    let m = p.method.to_ascii_lowercase();
    let shortcut = if httpx {
        match m.as_str() {
            "post" | "put" | "patch" => true,
            "get" | "head" | "options" | "delete" => !body.is_some(),
            _ => false,
        }
    } else {
        matches!(m.as_str(), "get" | "post" | "put" | "patch" | "delete" | "head" | "options")
    };
    let mut args = Vec::new();
    let call = if shortcut {
        format!("{lib}.{m}")
    } else {
        args.push(dq(&p.method));
        format!("{lib}.request")
    };
    args.push("url".into());
    args.extend(kwargs);
    let one_line = format!("{call}({})", args.join(", "));
    if one_line.len() + 11 <= 88 {
        let _ = writeln!(out, "\nresponse = {one_line}");
    } else {
        let _ = writeln!(out, "\nresponse = {call}(");
        for a in &args {
            let _ = writeln!(out, "    {a},");
        }
        out.push_str(")\n");
    }
    out.push_str("\nprint(response.status_code)\nprint(response.text)\n");
    out
}

// ---------------------------------------------------------------- httpie

/// Escapes HTTPie item separators in a field or header name.
fn httpie_key(k: &str) -> String {
    let mut out = String::new();
    for c in k.chars() {
        if matches!(c, ':' | '=' | '@' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn httpie(p: &Prepared, body: &Payload) -> String {
    let mut flags = Vec::new();
    match body {
        Payload::Form(..) => flags.push("--form".to_string()),
        Payload::Multipart(_) => flags.push("--multipart".to_string()),
        _ => {}
    }
    if p.settings.follow_redirects {
        flags.push("--follow".into());
    }
    if !p.settings.verify_tls {
        flags.push("--verify=no".into());
    }
    if p.settings.timeout_ms > 0 && p.settings.timeout_ms != DEFAULT_TIMEOUT_MS {
        flags.push(format!("--timeout={}", secs(p.settings.timeout_ms)));
    }
    if let Payload::Json(Value::Array(_), text) | Payload::Json(Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_), text) = body {
        flags.push(format!("--raw {}", sq(text)));
    }
    if let Payload::Text(t) = body {
        flags.push(format!("--raw {}", sq(t)));
    }

    let mut args = vec!["http".to_string()];
    let mut first = flags.join(" ");
    if !first.is_empty() {
        first.push(' ');
    }
    let _ = write!(first, "{} {}", p.method, sq(&p.url));
    args.push(first);
    for (k, v) in &p.headers {
        args.push(if v.is_empty() { sq(&format!("{};", httpie_key(k))) } else { sq(&format!("{}:{v}", httpie_key(k))) });
    }
    match body {
        Payload::Json(Value::Object(o), _) => {
            for (k, v) in o {
                args.push(match v {
                    Value::String(s) => sq(&format!("{}={s}", httpie_key(k))),
                    other => sq(&format!("{}:={}", httpie_key(k), other)),
                });
            }
        }
        Payload::Form(pairs, _) => {
            for (k, v) in pairs {
                args.push(sq(&format!("{}={v}", httpie_key(k))));
            }
        }
        Payload::Multipart(parts) => {
            for part in parts.iter() {
                if part.file.is_some() {
                    let mut spec = format!("{}@{}", httpie_key(&part.name), file_path(part));
                    if let Some(ct) = &part.content_type {
                        let _ = write!(spec, ";type={ct}");
                    }
                    args.push(sq(&spec));
                } else {
                    args.push(sq(&format!("{}={}", httpie_key(&part.name), part.value.as_deref().unwrap_or(""))));
                }
            }
        }
        Payload::Binary => args.push(format!("< {BINARY_FILE}")),
        _ => {}
    }
    shell_lines(args)
}

// ---------------------------------------------------------------- go

fn go_str(s: &str) -> String {
    if s.contains('\n') && !s.contains('`') && !s.contains('\r') {
        format!("`{s}`")
    } else {
        dq(s)
    }
}

const GO_PANIC: &str = "if err != nil {\n\t\tpanic(err)\n\t}";

fn go(p: &Prepared, body: &Payload) -> String {
    let mut imports = vec!["fmt", "io", "net/http"];
    let mut pre = String::new();
    let mut body_expr = "nil".to_string();
    let mut after_req = String::new();
    match body {
        Payload::None => {}
        Payload::Json(v, _) => {
            imports.push("strings");
            let pretty = serde_json::to_string_pretty(v).unwrap_or_default();
            let _ = writeln!(pre, "\tbody := strings.NewReader({})\n", go_str(&pretty));
            body_expr = "body".into();
        }
        Payload::Form(_, text) | Payload::Text(text) => {
            imports.push("strings");
            let _ = writeln!(pre, "\tbody := strings.NewReader({})\n", go_str(text));
            body_expr = "body".into();
        }
        Payload::Binary => {
            imports.push("os");
            let _ = writeln!(pre, "\tbody, err := os.Open({})\n\t{GO_PANIC}\n\tdefer body.Close()\n", dq(BINARY_FILE));
            body_expr = "body".into();
        }
        Payload::Multipart(parts) => {
            imports.extend(["bytes", "mime/multipart"]);
            pre.push_str("\tvar body bytes.Buffer\n\tmw := multipart.NewWriter(&body)\n");
            for part in parts.iter() {
                if part.file.is_some() {
                    if !imports.contains(&"os") {
                        imports.extend(["os", "path/filepath"]);
                    }
                    let _ = write!(
                        pre,
                        "\t{{\n\t\tf, err := os.Open({path})\n\t\tif err != nil {{\n\t\t\tpanic(err)\n\t\t}}\n\t\tpart, err := mw.CreateFormFile({name}, filepath.Base(f.Name()))\n\t\tif err != nil {{\n\t\t\tpanic(err)\n\t\t}}\n\t\tif _, err := io.Copy(part, f); err != nil {{\n\t\t\tpanic(err)\n\t\t}}\n\t\tf.Close()\n\t}}\n",
                        path = dq(&file_path(part)),
                        name = dq(&part.name),
                    );
                } else {
                    let _ = write!(
                        pre,
                        "\tif err := mw.WriteField({}, {}); err != nil {{\n\t\tpanic(err)\n\t}}\n",
                        dq(&part.name),
                        go_str(part.value.as_deref().unwrap_or(""))
                    );
                }
            }
            pre.push_str("\tif err := mw.Close(); err != nil {\n\t\tpanic(err)\n\t}\n\n");
            body_expr = "&body".into();
            after_req.push_str("\treq.Header.Set(\"Content-Type\", mw.FormDataContentType())\n");
        }
    }

    let mut client_fields = Vec::new();
    if p.settings.timeout_ms > 0 {
        imports.push("time");
        let t = if p.settings.timeout_ms.is_multiple_of(1000) {
            format!("{} * time.Second", p.settings.timeout_ms / 1000)
        } else {
            format!("{} * time.Millisecond", p.settings.timeout_ms)
        };
        client_fields.push(format!("Timeout: {t},"));
    }
    if !p.settings.verify_tls {
        imports.push("crypto/tls");
        client_fields.push("Transport: &http.Transport{\n\t\t\tTLSClientConfig: &tls.Config{InsecureSkipVerify: true},\n\t\t},".into());
    }
    if !p.settings.follow_redirects {
        client_fields.push(
            "CheckRedirect: func(req *http.Request, via []*http.Request) error {\n\t\t\treturn http.ErrUseLastResponse\n\t\t},".into(),
        );
    }
    imports.sort();
    imports.dedup();

    let mut out = String::from("package main\n\nimport (\n");
    for i in &imports {
        let _ = writeln!(out, "\t\"{i}\"");
    }
    out.push_str(")\n\nfunc main() {\n");
    out.push_str(&pre);
    let _ = writeln!(out, "\treq, err := http.NewRequest({}, {}, {body_expr})\n\t{GO_PANIC}", dq(&p.method), dq(&p.url));
    for (k, v) in &p.headers {
        let _ = writeln!(out, "\treq.Header.Add({}, {})", dq(k), dq(v));
    }
    out.push_str(&after_req);
    out.push('\n');
    if client_fields.is_empty() {
        out.push_str("\tclient := &http.Client{}\n");
    } else {
        out.push_str("\tclient := &http.Client{\n");
        for f in &client_fields {
            let _ = writeln!(out, "\t\t{f}");
        }
        out.push_str("\t}\n");
    }
    let _ = write!(
        out,
        "\tresp, err := client.Do(req)\n\t{GO_PANIC}\n\tdefer resp.Body.Close()\n\n\tdata, err := io.ReadAll(resp.Body)\n\t{GO_PANIC}\n\tfmt.Println(resp.Status)\n\tfmt.Println(string(data))\n}}\n"
    );
    out
}

// ---------------------------------------------------------------- powershell

fn ps(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// Single-quoted here-string for multi-line text, a plain literal otherwise.
fn ps_text(s: &str) -> String {
    if s.contains('\n') && !s.lines().any(|l| l.starts_with("'@")) {
        format!("@'\n{s}\n'@")
    } else {
        ps(s)
    }
}

fn powershell(p: &Prepared, body: &Payload) -> String {
    const STANDARD: &[&str] = &["Get", "Head", "Post", "Put", "Delete", "Trace", "Options", "Patch", "Merge"];
    let mut out = String::new();
    let mut params: Vec<(&str, String)> = vec![("Uri", ps(&p.url))];
    let method = STANDARD.iter().find(|m| m.eq_ignore_ascii_case(&p.method));
    match method {
        Some(m) => params.push(("Method", ps(m))),
        None => params.push(("CustomMethod", ps(&p.method))),
    }

    let headers = merged_headers(p, &["content-type", "user-agent"]);
    if !headers.is_empty() {
        out.push_str("$headers = @{\n");
        for (k, v) in &headers {
            let _ = writeln!(out, "    {} = {}", ps(k), ps(v));
        }
        out.push_str("}\n");
        params.push(("Headers", "$headers".into()));
    }
    if let Some(ct) = p.header("content-type") {
        params.push(("ContentType", ps(ct)));
    }
    if let Some(ua) = p.header("user-agent") {
        params.push(("UserAgent", ps(ua)));
    }
    match body {
        Payload::None => {}
        Payload::Json(_, t) | Payload::Form(_, t) | Payload::Text(t) => {
            let _ = writeln!(out, "$body = {}", ps_text(t));
            params.push(("Body", "$body".into()));
        }
        Payload::Binary => params.push(("InFile", ps(BINARY_FILE))),
        Payload::Multipart(parts) => {
            out.push_str("$form = @{\n");
            for part in parts.iter() {
                if part.file.is_some() {
                    let _ = writeln!(out, "    {} = Get-Item -LiteralPath {}", ps(&part.name), ps(&file_path(part)));
                } else {
                    let _ = writeln!(out, "    {} = {}", ps(&part.name), ps(part.value.as_deref().unwrap_or("")));
                }
            }
            out.push_str("}\n");
            params.push(("Form", "$form".into()));
        }
    }
    if !p.settings.follow_redirects {
        params.push(("MaximumRedirection", "0".into()));
    }
    if !p.settings.verify_tls {
        params.push(("SkipCertificateCheck", "$true".into()));
    }
    if p.settings.timeout_ms > 0 {
        params.push(("TimeoutSec", p.settings.timeout_ms.div_ceil(1000).to_string()));
    }
    if !out.is_empty() {
        out.push('\n');
    }
    let width = params.iter().map(|(k, _)| k.len()).max().unwrap_or(0);
    out.push_str("$params = @{\n");
    for (k, v) in &params {
        let _ = writeln!(out, "    {k:<width$} = {v}");
    }
    out.push_str("}\n\n$response = Invoke-RestMethod @params\n$response\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::RequestSettings;
    use std::path::PathBuf;

    fn prepared(method: &str, url: &str, headers: &[(&str, &str)], body: PreparedBody) -> Prepared {
        Prepared {
            method: method.into(),
            url: url.into(),
            headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            body,
            settings: RequestSettings::default(),
            missing: Vec::new(),
            cycles: Vec::new(),
        }
    }

    fn bytes(s: &str) -> PreparedBody {
        PreparedBody::Bytes { data: s.as_bytes().to_vec(), preview: s.into() }
    }

    fn json_post() -> Prepared {
        prepared(
            "POST",
            "https://api.example.com/users?x=1&y=2",
            &[("Content-Type", "application/json"), ("X-Note", "it's \"quoted\"")],
            bytes(r#"{"name":"O'Brien","quote":"say \"hi\"","ok":true,"none":null,"n":[1,2]}"#),
        )
    }

    fn multipart() -> Prepared {
        prepared(
            "POST",
            "https://upload.example.com/files",
            &[("Authorization", "Bearer abc")],
            PreparedBody::Multipart {
                parts: vec![
                    PreparedPart { name: "title".into(), value: Some("Q3 'final'".into()), file: None, content_type: None },
                    PreparedPart {
                        name: "file".into(),
                        value: None,
                        file: Some(PathBuf::from("/home/me/My Report.pdf")),
                        content_type: Some("application/pdf".into()),
                    },
                ],
            },
        )
    }

    #[test]
    fn curl_escapes_single_quotes() {
        let s = snippet(&json_post(), Lang::Curl);
        assert!(s.starts_with("curl 'https://api.example.com/users?x=1&y=2' \\\n"), "{s}");
        assert!(s.contains(r#"-H 'X-Note: it'\''s "quoted"'"#), "{s}");
        assert!(s.contains(r#"--data-raw '{"name":"O'\''Brien","#), "{s}");
        assert!(!s.contains("-X POST"));

        let s = snippet(&multipart(), Lang::Curl);
        assert!(s.contains(r#"--form-string 'title=Q3 '\''final'\'''"#), "{s}");
        assert!(s.contains("-F 'file=@/home/me/My Report.pdf;type=application/pdf'"), "{s}");
    }

    #[test]
    fn curl_method_and_flags() {
        let mut p = prepared("DELETE", "https://x.example/a", &[], PreparedBody::None);
        p.settings.verify_tls = false;
        p.settings.follow_redirects = false;
        p.settings.timeout_ms = 2500;
        assert_eq!(snippet(&p, Lang::Curl), "curl -X DELETE https://x.example/a \\\n  -k \\\n  --max-time 2.5");
    }

    #[test]
    fn fetch_json_and_multipart() {
        let s = snippet(&json_post(), Lang::Fetch);
        assert!(s.contains("method: \"POST\""), "{s}");
        assert!(s.contains(r#""X-Note": "it's \"quoted\"""#), "{s}");
        assert!(s.contains("body: JSON.stringify({\n    \"name\": \"O'Brien\""), "{s}");

        let s = snippet(&multipart(), Lang::Fetch);
        assert!(s.starts_with("import { readFile } from \"node:fs/promises\";"), "{s}");
        assert!(s.contains(
            "form.append(\"file\", new Blob([await readFile(\"/home/me/My Report.pdf\")], { type: \"application/pdf\" }), \"My Report.pdf\");"
        ), "{s}");
        assert!(s.contains("body: form"));
    }

    #[test]
    fn python_literals() {
        let s = snippet(&json_post(), Lang::PythonRequests);
        assert!(s.contains("    \"ok\": True,\n    \"none\": None,"), "{s}");
        assert!(s.contains("\"quote\": \"say \\\"hi\\\"\""), "{s}");
        assert!(s.contains("requests.post(url, headers=headers, json=payload, timeout=30)"), "{s}");

        let s = snippet(&multipart(), Lang::PythonHttpx);
        assert!(s.contains("data = {\n    \"title\": \"Q3 'final'\",\n}"), "{s}");
        assert!(s.contains("(\"file\", (\"My Report.pdf\", open(\"/home/me/My Report.pdf\", \"rb\"), \"application/pdf\")),"), "{s}");
        assert!(s.contains("follow_redirects=True"), "{s}");

        let form = prepared(
            "PATCH",
            "https://x.example/f",
            &[("Content-Type", "application/x-www-form-urlencoded")],
            bytes("a=1&a=2&b=x+y"),
        );
        let s = snippet(&form, Lang::PythonRequests);
        assert!(s.contains("\"a\": [\"1\", \"2\"],\n    \"b\": \"x y\","), "{s}");
    }

    #[test]
    fn httpie_items() {
        let s = snippet(&json_post(), Lang::Httpie);
        assert!(s.starts_with("http --follow POST 'https://api.example.com/users?x=1&y=2'"), "{s}");
        assert!(s.contains(r#"'name=O'\''Brien'"#), "{s}");
        assert!(s.contains(" ok:=true \\\n"), "{s}");
        assert!(s.contains("'n:=[1,2]'"), "{s}");
        let s = snippet(&multipart(), Lang::Httpie);
        assert!(s.contains("--multipart"));
        assert!(s.contains("'file@/home/me/My Report.pdf;type=application/pdf'"), "{s}");
    }

    #[test]
    fn go_program() {
        let s = snippet(&json_post(), Lang::Go);
        assert!(s.contains("import (\n\t\"fmt\"\n\t\"io\"\n\t\"net/http\"\n\t\"strings\"\n\t\"time\"\n)"), "{s}");
        assert!(s.contains("body := strings.NewReader(`{\n  \"name\": \"O'Brien\""), "{s}");
        assert!(s.contains("req.Header.Add(\"X-Note\", \"it's \\\"quoted\\\"\")"), "{s}");
        let s = snippet(&multipart(), Lang::Go);
        assert!(s.contains("\"mime/multipart\""));
        assert!(s.contains("mw.CreateFormFile(\"file\", filepath.Base(f.Name()))"));
        assert!(s.contains("req.Header.Set(\"Content-Type\", mw.FormDataContentType())"));
    }

    #[test]
    fn powershell_splatting() {
        let s = snippet(&json_post(), Lang::PowerShell);
        assert!(s.contains("'X-Note' = 'it''s \"quoted\"'"), "{s}");
        assert!(s.contains("ContentType = 'application/json'"), "{s}");
        assert!(s.contains("$body = '{\"name\":\"O''Brien\""), "{s}");
        assert!(s.contains("Method      = 'Post'"), "{s}");
        let s = snippet(&multipart(), Lang::PowerShell);
        assert!(s.contains("'file' = Get-Item -LiteralPath '/home/me/My Report.pdf'"), "{s}");
        assert!(s.contains("Form"));
    }

    #[test]
    fn lang_serde_names() {
        let names: Vec<String> = [Lang::Curl, Lang::Fetch, Lang::PythonRequests, Lang::PythonHttpx, Lang::Httpie, Lang::Go, Lang::PowerShell]
            .iter()
            .map(|l| serde_json::to_string(l).unwrap())
            .collect();
        assert_eq!(names, ["\"curl\"", "\"fetch\"", "\"python-requests\"", "\"python-httpx\"", "\"httpie\"", "\"go\"", "\"powershell\""]);
    }
}
