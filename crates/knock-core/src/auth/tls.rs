//! Client certificate helpers.

use anyhow::{anyhow, bail};
use base64::Engine;
use p12_keystore::{error::Error as P12Error, KeyStore, KeyStoreEntry, Pkcs12ImportPolicy};

/// Converts a PKCS#12 bundle into PEM (certificate chain followed by the
/// private key), which is what the HTTP client accepts.
pub fn pkcs12_to_pem(der: &[u8], passphrase: &str) -> anyhow::Result<Vec<u8>> {
    let store = KeyStore::from_pkcs12(der, passphrase, Pkcs12ImportPolicy::Relaxed).map_err(|e| match e {
        P12Error::MacError(_) | P12Error::UnpadError => {
            if passphrase.is_empty() {
                anyhow!("the PKCS#12 file is protected by a passphrase, but none is set")
            } else {
                anyhow!("wrong passphrase for the PKCS#12 file")
            }
        }
        P12Error::UnsupportedEncryptionScheme | P12Error::UnsupportedMacAlgorithm => {
            anyhow!("the PKCS#12 file uses an unsupported encryption ({e}); re-export it with AES-256 or 3DES")
        }
        other => anyhow!("not a readable PKCS#12 file: {other}"),
    })?;

    let mut certs: Vec<&[u8]> = Vec::new();
    let mut key: Option<&[u8]> = None;
    if let Some((_, chain)) = store.private_key_chain() {
        key = Some(chain.key().as_der());
        certs.extend(chain.certs().iter().map(|c| c.as_der()));
    }
    for (_, entry) in store.entries() {
        match entry {
            KeyStoreEntry::PrivateKeyChain(c) if key.is_none() => {
                key = Some(c.key().as_der());
                certs.extend(c.certs().iter().map(|c| c.as_der()));
            }
            KeyStoreEntry::Certificate(c) if !certs.contains(&c.as_der()) => certs.push(c.as_der()),
            _ => {}
        }
    }
    let Some(key) = key else {
        bail!("the PKCS#12 file contains no private key");
    };
    if certs.is_empty() {
        bail!("the PKCS#12 file contains no certificate");
    }

    let mut out = String::new();
    for c in certs {
        out.push_str(&pem_block("CERTIFICATE", c));
    }
    out.push_str(&pem_block("PRIVATE KEY", key));
    Ok(out.into_bytes())
}

fn pem_block(label: &str, der: &[u8]) -> String {
    let b64 = base64::engine::general_purpose::STANDARD.encode(der);
    let mut s = format!("-----BEGIN {label}-----\n");
    for line in b64.as_bytes().chunks(64) {
        s.push_str(std::str::from_utf8(line).unwrap_or_default());
        s.push('\n');
    }
    s.push_str(&format!("-----END {label}-----\n"));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    // Self-signed P-256 cert and key, AES-256-CBC, passphrase "hunter2".
    const BUNDLE: &[&str] = &[
        "MIIEBAIBAzCCA7IGCSqGSIb3DQEHAaCCA6MEggOfMIIDmzCCAkoGCSqGSIb3DQEHBqCCAjswggI3AgEAMIICMAYJKoZIhvcN",
        "AQcBMF8GCSqGSIb3DQEFDTBSMDEGCSqGSIb3DQEFDDAkBBAeddhqb82yMMhXjwHIz/OPAgIIADAMBggqhkiG9w0CCQUAMB0G",
        "CWCGSAFlAwQBKgQQF1Nb/vpbmCnmkpcrIQBq44CCAcDxpHu5WcMWrOMNWN+pFa9k1K50A6oYX4XaGnzan1JLafBpqcjHO6O0",
        "43u3qMYn+RQgh3Q59Jf9+2I+1hNO4cP3clamvLIP5mUA2AmzVp6B5mb3wqvOOysOafv4zFgxSyl6vEhJjkg87UdyTynSjeki",
        "W5G2RcSSyUO+0sCBj6y5kRpRbobVsO/UO5AT7IW7hXBXmE5fYqCt+U035rPVNtubgHS/mKg5b/nk7RN2y6h5YhCveGQC17BP",
        "tQ2UKdc4EwK+U0O0ibkDFJgHbex9jof+x4Ne6w8tntSMBzojRCEJKmgyElcsEKTSx1uepjaGZ38/ZnNZhHn+rdLN3aGA0ukT",
        "ACIe7d+mye80nwLt0dE8zGMPLViyN8hWs7DHiBx17WQeKpxSAZFNijOgiYbq/T3kAOoXdZniuRGqmp5EbNmhM2NE3EfBrIOr",
        "IRfQWshgVxMRzOonzggdZPlccNY+04ngS6AvfrSPYHBqu/GQIZrMNQosr3+VlYsmotnhkAeEcjdwBYw86GMoyOot+mv9wZtv",
        "Pu/LOeJXnCUa4fYPrr3gCK0MApP/WdqlYTOVmoXmWmjCrVejUYjzClOMiruAJYuUMIIBSQYJKoZIhvcNAQcBoIIBOgSCATYw",
        "ggEyMIIBLgYLKoZIhvcNAQwKAQKggfcwgfQwXwYJKoZIhvcNAQUNMFIwMQYJKoZIhvcNAQUMMCQEEGVzh8heMGNxjIYdYpae",
        "AWcCAggAMAwGCCqGSIb3DQIJBQAwHQYJYIZIAWUDBAEqBBA50AzZSSNOhbnv9knXgd7qBIGQjiOS5v6ImBkoqgLzr4Hqx+Ra",
        "VEFYvCot4irCBUEMlBtq5o/nMabUrkMB1KpZSGtbV/pd457JHMT8A6B6O8Oxjy2R0IL5+ZF9Bgl2z3HlJY1Nyj66pV3jcg4J",
        "ZOduBNEk0tWzn990wkgVqB9mYDiCo3PaNdHNZZt548Vm6Y7KSSSXOCTtBpsGf4JJ5iEpizv5MSUwIwYJKoZIhvcNAQkVMRYE",
        "FDlvmfdfFnAmo13BqOTmGGP88BtUMEkwMTANBglghkgBZQMEAgEFAAQgNtGDm4SYoc9Sh3eMaaNTcgaFSPpV0ZAcdlfyvXmR",
        "0HEEEBA69YVVCnj2q+FMLykb8xoCAggA",
    ];

    fn bundle() -> Vec<u8> {
        base64::engine::general_purpose::STANDARD.decode(BUNDLE.concat()).unwrap()
    }

    #[test]
    fn converts_bundle() {
        let pem = String::from_utf8(pkcs12_to_pem(&bundle(), "hunter2").unwrap()).unwrap();
        let cert = pem.find("-----BEGIN CERTIFICATE-----").unwrap();
        let key = pem.find("-----BEGIN PRIVATE KEY-----").unwrap();
        assert!(cert < key);
        assert_eq!(pem.matches("-----BEGIN").count(), 2);
    }

    #[test]
    fn wrong_passphrase() {
        let e = pkcs12_to_pem(&bundle(), "nope").unwrap_err().to_string();
        assert!(e.contains("wrong passphrase"), "{e}");
        let e = pkcs12_to_pem(&bundle(), "").unwrap_err().to_string();
        assert!(e.contains("none is set"), "{e}");
    }

    #[test]
    fn rejects_garbage() {
        assert!(pkcs12_to_pem(b"not a bundle", "x").is_err());
    }

    #[test]
    fn pem_lines_wrap_at_64() {
        let block = pem_block("CERTIFICATE", &[7u8; 100]);
        assert!(block.lines().all(|l| l.len() <= 64 || l.starts_with("-----")));
        assert!(block.ends_with("-----END CERTIFICATE-----\n"));
    }
}
