use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::Utc;
use hmac::{Hmac, Mac};
use md5::Md5;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

type HmacSha256 = Hmac<Sha256>;

fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

fn md5_hex(data: &[u8]) -> String {
    let mut hasher = Md5::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

/// Sign an HTTP request with AWS Signature Version 4.
/// Returns `(amz_date, payload_hash, authorization_header)`.
pub fn sign_aws_sigv4(
    method: &str,
    url_str: &str,
    headers: &[(String, String)],
    body: &[u8],
    access_key: &str,
    secret_key: &str,
    region: &str,
    service: &str,
    now_utc: Option<chrono::DateTime<Utc>>,
) -> Result<(String, String, String), String> {
    let url = reqwest::Url::parse(url_str).map_err(|e| format!("Invalid URL for SigV4: {e}"))?;
    let host = url.host_str().ok_or("Missing host for AWS SigV4")?;
    let host_header = match url.port() {
        Some(p) => format!("{host}:{p}"),
        None => host.to_string(),
    };

    let dt = now_utc.unwrap_or_else(Utc::now);
    let amz_date = dt.format("%Y%m%dT%H%M%SZ").to_string();
    let date_stamp = dt.format("%Y%m%d").to_string();
    let payload_hash = sha256_hex(body);

    let mut canon_headers: BTreeMap<String, String> = BTreeMap::new();
    canon_headers.insert("host".to_string(), host_header);
    canon_headers.insert("x-amz-date".to_string(), amz_date.clone());
    canon_headers.insert("x-amz-content-sha256".to_string(), payload_hash.clone());
    for (k, v) in headers {
        let lk = k.to_lowercase();
        if !lk.starts_with("x-auth-") && !lk.starts_with("x-aws-") {
            canon_headers.insert(lk, v.trim().to_string());
        }
    }

    let signed_headers: String = canon_headers
        .keys()
        .cloned()
        .collect::<Vec<_>>()
        .join(";");
    let canon_headers_str: String = canon_headers
        .iter()
        .map(|(k, v)| format!("{k}:{v}\n"))
        .collect();

    let canonical_uri = if url.path().is_empty() { "/" } else { url.path() };
    let mut query_pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    query_pairs.sort();
    let canonical_querystring = query_pairs
        .into_iter()
        .map(|(k, v)| format!("{}={}", urlencoding_rfc3986(&k), urlencoding_rfc3986(&v)))
        .collect::<Vec<_>>()
        .join("&");

    let canonical_request = format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        method.to_uppercase(),
        canonical_uri,
        canonical_querystring,
        canon_headers_str,
        signed_headers,
        payload_hash
    );

    let credential_scope = format!("{date_stamp}/{region}/{service}/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{}\n{}\n{}",
        amz_date,
        credential_scope,
        sha256_hex(canonical_request.as_bytes())
    );

    let k_date = hmac_sha256(format!("AWS4{secret_key}").as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, service.as_bytes());
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex::encode(hmac_sha256(&k_signing, string_to_sign.as_bytes()));

    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={access_key}/{credential_scope}, SignedHeaders={signed_headers}, Signature={signature}"
    );

    Ok((amz_date, payload_hash, authorization))
}

fn urlencoding_rfc3986(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// Build an HTTP `Authorization: Digest ...` header from a `WWW-Authenticate: Digest ...` challenge.
pub fn build_digest_header(
    www_authenticate: &str,
    method: &str,
    uri: &str,
    username: &str,
    password: &str,
    nc: &str,
    cnonce: &str,
) -> Result<String, String> {
    let realm = extract_digest_param(www_authenticate, "realm").unwrap_or_default();
    let nonce = extract_digest_param(www_authenticate, "nonce")
        .ok_or("Missing nonce in WWW-Authenticate Digest challenge")?;
    let qop = extract_digest_param(www_authenticate, "qop");
    let opaque = extract_digest_param(www_authenticate, "opaque");
    let algorithm = extract_digest_param(www_authenticate, "algorithm")
        .unwrap_or_else(|| "MD5".to_string())
        .to_uppercase();

    let hash_fn = |input: &str| -> String {
        if algorithm.contains("SHA-256") {
            sha256_hex(input.as_bytes())
        } else {
            md5_hex(input.as_bytes())
        }
    };

    let ha1 = hash_fn(&format!("{username}:{realm}:{password}"));
    let ha2 = hash_fn(&format!("{}:{uri}", method.to_uppercase()));

    let use_auth_qop = qop
        .as_deref()
        .map(|q| q.split(',').any(|p| p.trim() == "auth"))
        .unwrap_or(false);

    let response = if use_auth_qop {
        hash_fn(&format!("{ha1}:{nonce}:{nc}:{cnonce}:auth:{ha2}"))
    } else {
        hash_fn(&format!("{ha1}:{nonce}:{ha2}"))
    };

    let mut parts = vec![
        format!("username=\"{username}\""),
        format!("realm=\"{realm}\""),
        format!("nonce=\"{nonce}\""),
        format!("uri=\"{uri}\""),
        format!("algorithm={algorithm}"),
        format!("response=\"{response}\""),
    ];
    if use_auth_qop {
        parts.push("qop=auth".to_string());
        parts.push(format!("nc={nc}"));
        parts.push(format!("cnonce=\"{cnonce}\""));
    }
    if let Some(op) = opaque {
        parts.push(format!("opaque=\"{op}\""));
    }

    Ok(format!("Digest {}", parts.join(", ")))
}

fn extract_digest_param(header: &str, key: &str) -> Option<String> {
    let lower = header.to_lowercase();
    let needle_quoted = format!("{key}=\"");
    if let Some(idx) = lower.find(&needle_quoted) {
        let start = idx + needle_quoted.len();
        if let Some(end) = header[start..].find('"') {
            return Some(header[start..start + end].to_string());
        }
    }
    let needle_unquoted = format!("{key}=");
    if let Some(idx) = lower.find(&needle_unquoted) {
        let start = idx + needle_unquoted.len();
        let rest = &header[start..];
        let end = rest.find(',').unwrap_or(rest.len());
        return Some(rest[..end].trim().trim_matches('"').to_string());
    }
    None
}

/// Fetch an OAuth 2.0 `access_token` using the Client Credentials grant.
pub async fn fetch_oauth2_client_credentials(
    token_url: &str,
    client_id: &str,
    client_secret: &str,
    scope: Option<&str>,
) -> Result<String, String> {
    fetch_oauth2_token_with(&reqwest::Client::new(), token_url, client_id, client_secret, scope).await
}

/// The same with `client`, which decides which redirects are followed.
pub(crate) async fn fetch_oauth2_token_with(
    client: &reqwest::Client,
    token_url: &str,
    client_id: &str,
    client_secret: &str,
    scope: Option<&str>,
) -> Result<String, String> {
    let mut form = vec![
        ("grant_type", "client_credentials"),
        ("client_id", client_id),
        ("client_secret", client_secret),
    ];
    if let Some(s) = scope.filter(|s| !s.trim().is_empty()) {
        form.push(("scope", s));
    }

    let resp = client
        .post(token_url)
        .form(&form)
        .send()
        .await
        .map_err(|e| format!("OAuth2 token request failed: {e}"))?;

    let status = resp.status();
    let json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid OAuth2 token JSON: {e}"))?;

    if !status.is_success() {
        return Err(format!("OAuth2 error ({status}): {json}"));
    }

    json.get("access_token")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| format!("Missing `access_token` in OAuth2 response: {json}"))
}

/// Generate a PKCE `(code_verifier, code_challenge)` pair (S256).
pub fn generate_pkce_pair() -> (String, String) {
    let seed = format!(
        "bidhero-{}-{}",
        std::process::id(),
        Utc::now().timestamp_nanos_opt().unwrap_or(0)
    );
    let verifier = URL_SAFE_NO_PAD.encode(Sha256::digest(seed.as_bytes()));
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

/// The address to open in the browser. Only http and https, and every value is encoded: the
/// parts come from a collection, which someone else may have written.
pub fn pkce_authorization_url(
    auth_url: &str,
    client_id: &str,
    redirect_uri: &str,
    challenge: &str,
    scope: Option<&str>,
) -> Result<reqwest::Url, String> {
    let mut url = reqwest::Url::parse(auth_url).map_err(|e| format!("Invalid Auth URL: {e}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("The Auth URL must start with http:// or https://".into());
    }
    let mut query = url.query_pairs_mut();
    query
        .append_pair("response_type", "code")
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256");
    if let Some(scope) = scope.filter(|s| !s.trim().is_empty()) {
        query.append_pair("scope", scope);
    }
    drop(query);
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_address_is_a_web_address_with_encoded_values() {
        let build = |url: &str| pkce_authorization_url(url, "id&calc.exe", "http://127.0.0.1:1/callback", "ch", Some("read write\" & x"));
        let url = build("https://idp.example/authorize?tenant=a").unwrap();
        let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
        let expected = [
            ("tenant", "a"),
            ("response_type", "code"),
            ("client_id", "id&calc.exe"),
            ("redirect_uri", "http://127.0.0.1:1/callback"),
            ("code_challenge", "ch"),
            ("code_challenge_method", "S256"),
            ("scope", "read write\" & x"),
        ];
        assert_eq!(pairs, expected.map(|(k, v)| (k.to_string(), v.to_string())));
        assert!(!url.as_str().contains([' ', '"']), "{url}");

        for bad in ["file:///Applications/Calculator.app", "ms-msdt:/id x", "calc.exe", "", "-a Calculator", "{{authUrl}}"] {
            assert!(build(bad).is_err(), "{bad}");
        }
    }
    use chrono::TimeZone;

    #[test]
    fn signs_aws_sigv4_deterministically() {
        let fixed = Utc.with_ymd_and_hms(2026, 12, 18, 12, 0, 0).unwrap();
        let (date, hash, auth) = sign_aws_sigv4(
            "GET",
            "https://example.amazonaws.com/v1/items?b=2&a=1",
            &[],
            b"",
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            "us-east-1",
            "execute-api",
            Some(fixed),
        )
        .unwrap();

        assert_eq!(date, "20261218T120000Z");
        assert_eq!(
            hash,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20261218/us-east-1/execute-api/aws4_request"));
        assert!(auth.contains("SignedHeaders=host;x-amz-content-sha256;x-amz-date"));
    }

    #[test]
    fn builds_digest_authorization_header() {
        let challenge = r#"Digest realm="api@example.com", qop="auth", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", opaque="5ccc069c403ebaf9f0171e9517f40e41""#;
        let auth = build_digest_header(
            challenge,
            "GET",
            "/dir/index.html",
            "Mufasa",
            "Circle Of Life",
            "00000001",
            "0a4f113b",
        )
        .unwrap();
        assert!(auth.starts_with("Digest username=\"Mufasa\", realm=\"api@example.com\""));
        assert!(auth.contains("qop=auth, nc=00000001, cnonce=\"0a4f113b\""));
        assert!(auth.contains("response=\""));
    }
}
