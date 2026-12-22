//! Minimal HTTP server for the ground dashboard.
//!
//! Routes: `/` dashboard, `/app.js`, `/style.css`, `/api/state` (JSON
//! snapshot), `/healthz`. Localhost-oriented, unauthenticated, no TLS: it is
//! a development observability tool, not a ground-segment service.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::thread::JoinHandle;
use std::time::Duration;

const INDEX_HTML: &str = include_str!("../web/index.html");
const APP_JS: &str = include_str!("../web/app.js");
const STYLE_CSS: &str = include_str!("../web/style.css");

/// Errors from the dashboard server.
#[derive(Debug)]
pub enum HttpError {
    Io(String),
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HttpError::Io(msg) => write!(f, "http I/O error: {msg}"),
        }
    }
}

impl std::error::Error for HttpError {}

/// Background dashboard server.
pub struct DashboardServer {
    addr: SocketAddr,
    state: Arc<RwLock<String>>,
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl DashboardServer {
    /// Bind to `127.0.0.1:port` (port 0 picks a free port) and start serving.
    pub fn start(port: u16) -> Result<Self, HttpError> {
        let listener = TcpListener::bind(("127.0.0.1", port))
            .map_err(|e| HttpError::Io(format!("bind 127.0.0.1:{port}: {e}")))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| HttpError::Io(format!("set_nonblocking: {e}")))?;
        let addr = listener
            .local_addr()
            .map_err(|e| HttpError::Io(format!("local_addr: {e}")))?;
        let state = Arc::new(RwLock::new("{\"status\":\"starting\"}".to_string()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let handle = {
            let state = Arc::clone(&state);
            let shutdown = Arc::clone(&shutdown);
            std::thread::spawn(move || {
                while !shutdown.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let _ = handle_connection(stream, &state);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(_) => break,
                    }
                }
            })
        };
        Ok(Self {
            addr,
            state,
            shutdown,
            handle: Some(handle),
        })
    }

    /// Actual bound address.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Dashboard URL.
    pub fn url(&self) -> String {
        format!("http://{}/", self.addr)
    }

    /// Replace the JSON served by `/api/state`.
    pub fn set_state(&self, json: String) {
        if let Ok(mut guard) = self.state.write() {
            *guard = json;
        }
    }

    /// Current JSON served by `/api/state`.
    pub fn state(&self) -> String {
        self.state
            .read()
            .map(|s| s.clone())
            .unwrap_or_else(|_| "{}".to_string())
    }

    /// Stop the server and join its thread.
    pub fn stop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for DashboardServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn handle_connection(mut stream: TcpStream, state: &RwLock<String>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut reader = BufReader::new(stream.try_clone()?);

    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    // Drain headers (bounded).
    let mut line = String::new();
    let mut total = request_line.len();
    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        total += n;
        if total > 8 * 1024 {
            break;
        }
    }

    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_path = parts.next().unwrap_or("/");
    let path = raw_path.split('?').next().unwrap_or("/");

    let (status, content_type, body): (u16, &str, String) = if method != "GET" {
        (
            405,
            "text/plain; charset=utf-8",
            "method not allowed".to_string(),
        )
    } else {
        match path {
            "/" => (200, "text/html; charset=utf-8", INDEX_HTML.to_string()),
            "/app.js" => (
                200,
                "application/javascript; charset=utf-8",
                APP_JS.to_string(),
            ),
            "/style.css" => (200, "text/css; charset=utf-8", STYLE_CSS.to_string()),
            "/api/state" => (
                200,
                "application/json",
                state
                    .read()
                    .map(|s| s.clone())
                    .unwrap_or_else(|_| "{}".to_string()),
            ),
            "/healthz" => (200, "text/plain; charset=utf-8", "ok".to_string()),
            _ => (404, "text/plain; charset=utf-8", "not found".to_string()),
        }
    };

    let reason = match status {
        200 => "OK",
        405 => "Method Not Allowed",
        _ => "Not Found",
    };
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(response.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn request(addr: SocketAddr, raw: &str) -> String {
        let mut stream = TcpStream::connect(addr).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        stream.write_all(raw.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    fn serves_state_and_assets() {
        let server = DashboardServer::start(0).unwrap();
        server.set_state("{\"hello\":1}".to_string());
        let addr = server.addr();

        let state = request(addr, "GET /api/state HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(state.starts_with("HTTP/1.1 200 OK"), "{state}");
        assert!(state.contains("application/json"));
        assert!(state.ends_with("{\"hello\":1}"));

        let index = request(addr, "GET / HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(index.starts_with("HTTP/1.1 200 OK"));
        assert!(index.contains("<!DOCTYPE html>"));

        let js = request(addr, "GET /app.js HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(js.starts_with("HTTP/1.1 200 OK"));

        let css = request(addr, "GET /style.css HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(css.starts_with("HTTP/1.1 200 OK"));

        let health = request(addr, "GET /healthz HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(health.ends_with("ok"));

        let missing = request(addr, "GET /nope HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(missing.starts_with("HTTP/1.1 404 Not Found"));

        let post = request(addr, "POST /api/state HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(post.starts_with("HTTP/1.1 405 Method Not Allowed"));
    }

    #[test]
    fn url_and_state_accessors() {
        let server = DashboardServer::start(0).unwrap();
        assert!(server.url().starts_with("http://127.0.0.1:"));
        assert_eq!(server.state(), "{\"status\":\"starting\"}");
    }
}
