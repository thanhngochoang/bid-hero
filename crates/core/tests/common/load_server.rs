//! A local server whose delays and failures are known, and helpers to run load tests against it.

use super::{RecordedRequest, TempWorkspace};
use http_client_core::{
    load::{LoadReport, LoadTarget, LoadTest},
    runner::Uploads,
};
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::watch,
};

pub struct Reply {
    pub status: u16,
    /// Extra header lines, each ending in `\r\n`.
    pub headers: String,
    pub body: String,
    pub delay: Duration,
}

pub fn ok(body: &str) -> Reply {
    Reply { status: 200, headers: String::new(), body: body.into(), delay: Duration::ZERO }
}

pub type Route = Arc<dyn Fn(&RecordedRequest, usize) -> Reply + Send + Sync>;

/// Keeps connections open, unlike the shared stub. Runs on its own threads, so a busy test
/// does not slow it down.
pub struct Server {
    pub port: u16,
    pub connections: Arc<AtomicUsize>,
    pub requests: Arc<Mutex<Vec<RecordedRequest>>>,
    /// From having read a request until its response is written.
    pub micros: Arc<Mutex<Vec<u64>>>,
    runtime: Option<tokio::runtime::Runtime>,
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl Server {
    /// `route` gets each request and its number, from 0.
    pub fn start(route: impl Fn(&RecordedRequest, usize) -> Reply + Send + Sync + 'static) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut server = Self {
            port: listener.local_addr().unwrap().port(),
            connections: Arc::default(),
            requests: Arc::default(),
            micros: Arc::default(),
            runtime: None,
        };
        let (connections, requests, micros) =
            (server.connections.clone(), server.requests.clone(), server.micros.clone());
        let route: Route = Arc::new(route);
        runtime.spawn(async move {
            let listener = TcpListener::from_std(listener).unwrap();
            while let Ok((socket, _)) = listener.accept().await {
                connections.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(serve(socket, route.clone(), requests.clone(), micros.clone()));
            }
        });
        server.runtime = Some(runtime);
        server
    }

    pub fn count(&self) -> u64 {
        self.requests.lock().unwrap().len() as u64
    }
}

pub async fn serve(
    socket: TcpStream,
    route: Route,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    micros: Arc<Mutex<Vec<u64>>>,
) {
    socket.set_nodelay(true).unwrap();
    let mut socket = BufReader::new(socket);
    while let Some(request) = read(&mut socket).await {
        let begin = Instant::now();
        let number = {
            let mut all = requests.lock().unwrap();
            all.push(request.clone());
            all.len() - 1
        };
        let reply = route(&request, number);
        tokio::time::sleep(reply.delay).await;
        let text = format!(
            "HTTP/1.1 {} X\r\n{}Content-Length: {}\r\n\r\n{}",
            reply.status,
            reply.headers,
            reply.body.len(),
            reply.body
        );
        if socket.get_mut().write_all(text.as_bytes()).await.is_err() {
            return;
        }
        micros.lock().unwrap().push(begin.elapsed().as_micros() as u64);
    }
}

pub async fn read(socket: &mut BufReader<TcpStream>) -> Option<RecordedRequest> {
    let mut first = String::new();
    if socket.read_line(&mut first).await.ok()? == 0 {
        return None;
    }
    let mut words = first.split_whitespace();
    let (method, target) = (words.next()?.to_string(), words.next()?.to_string());
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        socket.read_line(&mut line).await.ok()?;
        let Some((name, value)) = line.trim_end().split_once(':') else { break };
        headers.push((name.to_string(), value.trim().to_string()));
    }
    let mut request = RecordedRequest { method, target, headers, body: String::new() };
    let length = request.header("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut body = vec![0; length];
    socket.read_exact(&mut body).await.ok()?;
    request.body = String::from_utf8(body).ok()?;
    Some(request)
}

pub const HINT: LoadTarget<'static> = LoadTarget {
    active_env: None,
    index: None,
    allow_hosts: Vec::new(),
    allow_hint: "Allow {host} first.",
    settings: Vec::new(),
    uploads: Uploads::Anywhere,
};

pub fn target(settings: &[(&str, &str)]) -> LoadTarget<'static> {
    LoadTarget { settings: settings.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), ..HINT }
}

pub fn prepare(ws: &TempWorkspace, content: &str, target: LoadTarget<'_>) -> Result<LoadTest, String> {
    ws.write("t.http", content);
    LoadTest::prepare(&ws.root, "t.http", target)
}

pub async fn run(content: &str, target: LoadTarget<'_>) -> Result<LoadReport, String> {
    let ws = TempWorkspace::new("load");
    let (_stop, stopped) = watch::channel(false);
    prepare(&ws, content, target)?.run(stopped, |_| {}).await
}

pub fn get(server: &Server) -> String {
    format!("### Get\nGET http://127.0.0.1:{}/a\n", server.port)
}

/// A request with a script, to the server's `path`.
pub fn scripted(server: &Server, path: &str, script: &str) -> String {
    format!("### {path}\nGET http://127.0.0.1:{}{path}\n\n> {{%\n{script}\n%}}\n\n", server.port)
}
