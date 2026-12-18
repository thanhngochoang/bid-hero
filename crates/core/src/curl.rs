use base64::{engine::general_purpose::STANDARD, Engine as _};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CurlParseError {
    #[error("Không thể tách cú pháp shell: {0}")]
    ShellSplit(String),
    #[error("Không tìm thấy URL trong lệnh curl")]
    MissingUrl,
}

/// Convert a `curl` command string into `.http` request format.
pub fn curl_to_http(input: &str) -> Result<String, CurlParseError> {
    let normalized = input.replace("\\\r\n", " ").replace("\\\n", " ");
    let tokens = shell_words::split(&normalized)
        .map_err(|e| CurlParseError::ShellSplit(e.to_string()))?;

    let mut method: Option<String> = None;
    let mut url: Option<String> = None;
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut data_parts: Vec<String> = Vec::new();
    let mut force_get = false;

    let mut i = 0;
    while i < tokens.len() {
        let tok = &tokens[i];
        if i == 0 && tok == "curl" {
            i += 1;
            continue;
        }

        match tok.as_str() {
            "-X" | "--request" => {
                if let Some(m) = tokens.get(i + 1) {
                    method = Some(m.to_uppercase());
                    i += 2;
                    continue;
                }
            }
            "-H" | "--header" => {
                if let Some(h) = tokens.get(i + 1) {
                    if let Some((k, v)) = h.split_once(':') {
                        headers.push((k.trim().to_string(), v.trim().to_string()));
                    }
                    i += 2;
                    continue;
                }
            }
            "-d" | "--data" | "--data-raw" | "--data-binary" | "--data-urlencode" => {
                if let Some(d) = tokens.get(i + 1) {
                    data_parts.push(d.clone());
                    i += 2;
                    continue;
                }
            }
            "-u" | "--user" => {
                if let Some(creds) = tokens.get(i + 1) {
                    let encoded = STANDARD.encode(creds.as_bytes());
                    headers.push(("Authorization".into(), format!("Basic {encoded}")));
                    i += 2;
                    continue;
                }
            }
            "-A" | "--user-agent" => {
                if let Some(ua) = tokens.get(i + 1) {
                    headers.push(("User-Agent".into(), ua.clone()));
                    i += 2;
                    continue;
                }
            }
            "-b" | "--cookie" => {
                if let Some(c) = tokens.get(i + 1) {
                    headers.push(("Cookie".into(), c.clone()));
                    i += 2;
                    continue;
                }
            }
            "-G" | "--get" => force_get = true,
            "--compressed" | "-s" | "--silent" | "-i" | "--include" | "-L" | "--location" => {}
            s if !s.starts_with('-') && url.is_none() => {
                url = Some(s.to_string());
            }
            _ => {}
        }
        i += 1;
    }

    let mut final_url = url.ok_or(CurlParseError::MissingUrl)?;
    let final_method = if force_get {
        if !data_parts.is_empty() {
            let sep = if final_url.contains('?') { "&" } else { "?" };
            final_url = format!("{final_url}{sep}{}", data_parts.join("&"));
            data_parts.clear();
        }
        "GET".to_string()
    } else {
        method.unwrap_or_else(|| {
            if data_parts.is_empty() {
                "GET".into()
            } else {
                "POST".into()
            }
        })
    };

    let mut out = format!("### Imported from cURL\n{final_method} {final_url}\n");
    for (k, v) in &headers {
        out.push_str(&format!("{k}: {v}\n"));
    }

    if !data_parts.is_empty() {
        let raw_body = data_parts.join("&");
        let pretty = serde_json::from_str::<serde_json::Value>(&raw_body)
            .and_then(|v| serde_json::to_string_pretty(&v))
            .unwrap_or(raw_body);
        out.push('\n');
        out.push_str(&pretty);
        out.push('\n');
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_multiline_post_json_curl() {
        let cmd = r#"curl -X POST 'https://api.example.com/v1/users' \
            -H 'Content-Type: application/json' \
            -H 'Authorization: Bearer secret' \
            -d '{"name":"Alice","role":"admin"}'"#;

        let http = curl_to_http(cmd).unwrap();
        assert!(http.contains("POST https://api.example.com/v1/users\n"));
        assert!(http.contains("Content-Type: application/json\n"));
        assert!(http.contains("Authorization: Bearer secret\n"));
        assert!(http.contains("\"name\": \"Alice\""));
    }

    #[test]
    fn infers_post_when_data_present_without_x() {
        let cmd = r#"curl https://api.example.com/items -d '{"id":1}'"#;
        let http = curl_to_http(cmd).unwrap();
        assert!(http.contains("POST https://api.example.com/items\n"));
    }

    #[test]
    fn converts_get_with_query_data() {
        let cmd = r#"curl -G https://api.example.com/search -d 'q=rust' -d 'limit=10'"#;
        let http = curl_to_http(cmd).unwrap();
        assert!(http.contains("GET https://api.example.com/search?q=rust&limit=10\n"));
    }

    #[test]
    fn converts_basic_auth() {
        let cmd = r#"curl -u user:pass https://api.example.com/me"#;
        let http = curl_to_http(cmd).unwrap();
        assert!(http.contains("Authorization: Basic dXNlcjpwYXNz\n"));
    }
}
