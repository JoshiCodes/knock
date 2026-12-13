//! Plain-language explanations for OAuth errors: why it happened and what to do.

use super::config::{ClientAuth, OauthConfig};
use super::Metadata;

pub fn token_error(error: &str, description: &str, cfg: &OauthConfig, meta: Option<&Metadata>, grant: &str) -> String {
    let d = description.to_lowercase();
    match error {
        "redirect_uri_mismatch" => redirect_mismatch(cfg),
        "invalid_grant" => {
            let mut h = String::from("The provider rejected the grant. Usual causes:\n");
            match grant {
                "refresh_token" => h.push_str(
                    "• The refresh token expired, was revoked, or was rotated by an earlier refresh (many providers allow each refresh token only once).\n• The user logged out or changed the password.\nLog in again; knock does that automatically on the next send.",
                ),
                "authorization_code" => {
                    h.push_str("• The authorization code was already used or is older than its lifetime (often 30-60 s).\n");
                    if cfg.pkce {
                        h.push_str("• The PKCE code_verifier does not match the code_challenge from the login.\n");
                    }
                    h.push_str("• redirect_uri in the token request differs from the one in the login.\nRun the login again; codes cannot be reused.");
                }
                "password" => h.push_str("• Wrong username or password, or the account needs interaction (MFA, consent) that the password grant cannot do."),
                _ => h.push_str("• Check the grant type and its parameters."),
            }
            if d.contains("pkce") || d.contains("code_verifier") {
                h.push_str("\nThe description mentions PKCE: the verifier sent does not match the challenge.");
            }
            h
        }
        "invalid_client" | "unauthorized_client" => {
            let mut h = String::new();
            if cfg.client_secret.is_empty() && matches!(cfg.client_auth, ClientAuth::Basic | ClientAuth::Post) {
                h.push_str("The client secret is empty. Store it with {{secret.clientSecret}} or switch to a public client (client authentication: none).\n");
            }
            let other = match cfg.client_auth {
                ClientAuth::Basic => "client_secret_post (secret in the form body)",
                ClientAuth::Post => "client_secret_basic (Authorization header)",
                ClientAuth::None => "client_secret_basic or client_secret_post",
                ClientAuth::PrivateKeyJwt => "checking that the public key registered for the client matches the private key, the key id (kid) and the algorithm, and that the provider's clock is close to yours. If none of that helps, try client_secret_basic",
            };
            h.push_str(&format!("The provider did not accept the client credentials. Try {other}"));
            if let Some(m) = meta {
                if !m.token_endpoint_auth_methods.is_empty() {
                    h.push_str(&format!("; it supports {}", m.token_endpoint_auth_methods.join(", ")));
                }
            }
            h.push_str(".\n");
            if error == "unauthorized_client" {
                h.push_str(&format!("The client may not be allowed to use the {grant} grant. Enable it for this client at the provider."));
            } else {
                h.push_str("Also check that client id and secret belong together and to this realm/tenant.");
            }
            h
        }
        "invalid_scope" => {
            let mut h = format!("At least one requested scope is unknown or not allowed for this client. Requested: {}.", cfg.scope_string());
            if let Some(m) = meta {
                if !m.scopes_supported.is_empty() {
                    let unknown: Vec<&String> = cfg.scopes.iter().filter(|s| !m.scopes_supported.contains(s)).collect();
                    if !unknown.is_empty() {
                        h.push_str(&format!(
                            "\nNot listed in the provider's discovery document: {}.",
                            unknown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
                        ));
                    }
                }
            }
            h
        }
        "invalid_request" if d.contains("code_challenge") || d.contains("pkce") => pkce(cfg, meta),
        "invalid_request" if d.contains("redirect") => redirect_mismatch(cfg),
        "unsupported_grant_type" => format!("The provider does not support the {grant} grant at this endpoint, or not for this client."),
        "access_denied" => "The user (or a policy) denied the request on the consent screen.".into(),
        "authorization_pending" | "slow_down" => "Waiting for the user to finish the device login.".into(),
        "expired_token" => "The device code expired before the user finished. Start the login again.".into(),
        "consent_required" | "interaction_required" | "login_required" => {
            "The provider needs the user to interact. Remove prompt=none from the extra parameters, or log in again.".into()
        }
        _ => {
            if d.contains("redirect") {
                redirect_mismatch(cfg)
            } else if d.contains("pkce") || d.contains("code_challenge") {
                pkce(cfg, meta)
            } else {
                "See the provider's description above and the full response in this step.".into()
            }
        }
    }
}

pub fn redirect_mismatch(cfg: &OauthConfig) -> String {
    let uri = cfg.redirect_uri();
    let mut h = format!(
        "The redirect URI must match the one registered at the provider exactly, character for character.\nknock sent:  {uri}\n"
    );
    if uri.contains("127.0.0.1") {
        h.push_str(&format!("Also common: {}\n", uri.replace("127.0.0.1", "localhost")));
    } else if uri.contains("localhost") {
        h.push_str(&format!("Also common: {}\n", uri.replace("localhost", "127.0.0.1")));
    }
    h.push_str("Check port, http vs https, localhost vs 127.0.0.1 and a trailing slash. Copy the URI from the top of the OAuth settings into the provider's allowed redirect URIs.");
    h
}

fn pkce(cfg: &OauthConfig, meta: Option<&Metadata>) -> String {
    let mut h = if cfg.pkce {
        "PKCE was sent (S256). The provider may expect a different method.".to_string()
    } else {
        "The provider requires PKCE. Turn on PKCE in the OAuth settings.".to_string()
    };
    if let Some(m) = meta {
        if !m.code_challenge_methods.is_empty() {
            h.push_str(&format!(" Supported methods: {}.", m.code_challenge_methods.join(", ")));
        }
    }
    h
}

pub fn connect_error(what: &str, err: &str) -> String {
    let e = err.to_lowercase();
    if e.contains("certificate") || e.contains("tls") || e.contains("handshake") || e.contains("unknown issuer") {
        format!("TLS failed while reaching the {what}: {err}\nIf the provider uses a private CA, add it under Collection settings → Extra CA certificates. For a quick local test you can turn off TLS verification in the OAuth settings.")
    } else if e.contains("dns") || e.contains("resolve") || e.contains("lookup") {
        format!("The host of the {what} could not be resolved. Check the URL and your network/VPN.")
    } else if e.contains("refused") {
        format!("Connection refused by the {what}. Is the server running and the port right?")
    } else {
        format!("Could not reach the {what}: {err}")
    }
}
