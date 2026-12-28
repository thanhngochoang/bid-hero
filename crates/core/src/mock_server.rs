use crate::{http_file::parse_http_file, workspace::list_workspace_files};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, path::Path, sync::Arc};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::oneshot,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MockRouteInfo {
    pub method: String,
    pub path: String,
    pub collection: String,
    pub name: String,
}

pub struct MockServerHandle {
    pub port: u16,
    pub routes: Vec<MockRouteInfo>,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

impl MockServerHandle {
    pub fn stop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

/// Extract the URL path from a `.http` URL (e.g. `{{baseUrl}}/users?a=1` -> `/users`).
pub fn normalize_mock_path(raw_url: &str) -> String {
    let without_query = raw_url.split('?').next().unwrap_or(raw_url);
    let after_scheme = if let Some(idx) = without_query.find("://") {
        let rest = &without_query[idx + 3..];
        match rest.find('/') {
            Some(s) => &rest[s..],
            None => "/",
        }
    } else if without_query.starts_with("{{") {
        match without_query.find("}}") {
            Some(end) => {
                let tail = &without_query[end + 2..];
                if tail.is_empty() { "/" } else { tail }
            }
            None => without_query,
        }
    } else {
        without_query
    };

    if after_scheme.starts_with('/') {
        after_scheme.to_string()
    } else {
        format!("/{after_scheme}")
    }
}

pub fn collect_mock_routes(workspace_root: &Path) -> Vec<(MockRouteInfo, String)> {
    let Ok(entries) = list_workspace_files(workspace_root) else {
        return vec![];
    };
    let mut routes = Vec::new();
    for entry in entries.into_iter().filter(|e| !e.is_draft) {
        let raw = fs::read_to_string(workspace_root.join(&entry.path)).unwrap_or_default();
        let parsed = parse_http_file(&raw);
        let col = entry.path.strip_suffix(".http").unwrap_or(&entry.path).to_string();

        for req in parsed.requests {
            let path = normalize_mock_path(&req.url);
            let body = req.body.unwrap_or_else(|| {
                serde_json::json!({
                    "mock": true,
                    "method": req.method,
                    "path": path,
                    "name": req.name
                })
                .to_string()
            });
            routes.push((
                MockRouteInfo {
                    method: req.method,
                    path,
                    collection: col.clone(),
                    name: req.name,
                },
                body,
            ));
        }
    }
    routes
}

/// An exact route, else one whose `{{variable}}` segments line up with the requested path.
fn find_route<'a>(
    routes: &'a HashMap<(String, String), String>,
    method: &str,
    path: &str,
) -> Option<&'a String> {
    if let Some(body) = routes.get(&(method.to_string(), path.to_string())) {
        return Some(body);
    }
    let mut matches: Vec<_> = routes
        .iter()
        .filter(|((m, template), _)| m == method && matches_template(template, path))
        .collect();
    // HashMap order is random; keep the answer stable when several templates match.
    matches.sort_by(|a, b| a.0.cmp(b.0));
    matches.first().map(|(_, body)| *body)
}

fn matches_template(template: &str, path: &str) -> bool {
    template.contains("{{")
        && template.split('/').count() == path.split('/').count()
        && template
            .split('/')
            .zip(path.split('/'))
            .all(|(t, p)| t == p || (t.contains("{{") && !p.is_empty()))
}

pub async fn start_mock_server(
    workspace_root: &Path,
    port: u16,
) -> Result<MockServerHandle, String> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(|e| format!("Failed to bind mock server on 127.0.0.1:{port}: {e}"))?;
    let actual_port = listener.local_addr().map_err(|e| e.to_string())?.port();

    let collected = collect_mock_routes(workspace_root);
    let route_infos: Vec<MockRouteInfo> = collected.iter().map(|(info, _)| info.clone()).collect();
    let route_map: Arc<HashMap<(String, String), String>> = Arc::new(
        collected
            .into_iter()
            .map(|(info, body)| ((info.method, info.path), body))
            .collect(),
    );

    let (tx, mut rx) = oneshot::channel::<()>();

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut rx => break,
                accepted = listener.accept() => {
                    let Ok((mut socket, _)) = accepted else { continue; };
                    let map = Arc::clone(&route_map);
                    tokio::spawn(async move {
                        let mut buf = [0u8; 4096];
                        let Ok(n) = socket.read(&mut buf).await else { return; };
                        let req_str = String::from_utf8_lossy(&buf[..n]);
                        let first_line = req_str.lines().next().unwrap_or("");
                        let mut parts = first_line.split_whitespace();
                        let method = parts.next().unwrap_or("GET").to_uppercase();
                        let raw_path = parts.next().unwrap_or("/");
                        let path = raw_path.split('?').next().unwrap_or("/").to_string();

                        let (status_line, body) = match find_route(&map, &method, &path) {
                            Some(b) => ("HTTP/1.1 200 OK", b.clone()),
                            None => (
                                "HTTP/1.1 404 Not Found",
                                serde_json::json!({
                                    "error": "No mock route matched",
                                    "method": method,
                                    "path": path
                                }).to_string(),
                            ),
                        };

                        let resp = format!(
                            "{status_line}\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = socket.write_all(resp.as_bytes()).await;
                    });
                }
            }
        }
    });

    Ok(MockServerHandle {
        port: actual_port,
        routes: route_infos,
        shutdown_tx: Some(tx),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_mock_paths_from_http_urls() {
        assert_eq!(normalize_mock_path("{{baseUrl}}/users?limit=5"), "/users");
        assert_eq!(normalize_mock_path("https://api.example.com/v1/orders"), "/v1/orders");
        assert_eq!(normalize_mock_path("{{baseUrl}}"), "/");
    }
}
