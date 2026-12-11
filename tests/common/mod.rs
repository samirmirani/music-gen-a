//! Starts a real server on a free port with a demo library and a temp song file.
#![allow(dead_code)]

use musicgen::app::App;
use musicgen::demo::demo_library;
use musicgen::http::{serve, Request, Response};
use musicgen::song::Song;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

static N: AtomicU32 = AtomicU32::new(0);

pub struct Server {
    pub addr: SocketAddr,
    pub dir: PathBuf,
    pub app: Arc<App>,
}

pub fn start_with(song: Song) -> Server {
    start_full(song, &[])
}

pub fn start_with_hosts(hosts: &[&str]) -> Server {
    start_full(Song::demo(), hosts)
}

fn start_full(song: Song, hosts: &[&str]) -> Server {
    let dir = std::env::temp_dir().join(format!(
        "mg-it-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    demo_library(&dir.join("library")).unwrap();
    let mut app = App::new(
        song,
        dir.join("library"),
        musicgen::pack::default_dir(),
        Some(dir.join("song.json")),
    );
    app.allow_hosts = hosts.iter().map(|h| h.to_string()).collect();
    let app = Arc::new(app);
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let a = app.clone();
    let h: Arc<dyn Fn(&Request) -> Response + Send + Sync> = Arc::new(move |r| a.route(r));
    std::thread::spawn(move || serve(l, h));
    Server { addr, dir, app }
}

pub fn start() -> Server {
    start_with(Song::demo())
}

/// Sends a request; returns status, headers and body.
pub fn req(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&str>,
    extra: &[(&str, &str)],
) -> (u16, String, Vec<u8>) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    let mut head = format!("{method} {path} HTTP/1.1\r\n");
    if !extra.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        head.push_str(&format!("Host: {addr}\r\n"));
    }
    for (k, v) in extra {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    let b = body.unwrap_or("");
    if body.is_some() {
        head.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            b.len()
        ));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes()).unwrap();
    s.write_all(b.as_bytes()).unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).unwrap();
    let split = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let headers = String::from_utf8_lossy(&out[..split]).to_string();
    let status: u16 = headers[9..12].parse().unwrap();
    (status, headers, out[split + 4..].to_vec())
}

pub fn json(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&serde_json::Value>,
) -> (u16, serde_json::Value) {
    let b = body.map(|v| v.to_string());
    let (st, _, out) = req(addr, method, path, b.as_deref(), &[]);
    (
        st,
        serde_json::from_slice(&out).unwrap_or(serde_json::Value::Null),
    )
}

pub fn mcp(
    addr: SocketAddr,
    id: u64,
    method: &str,
    params: serde_json::Value,
) -> serde_json::Value {
    let (_, v) = json(
        addr,
        "POST",
        "/mcp",
        Some(&serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})),
    );
    v
}

pub fn tool(addr: SocketAddr, name: &str, args: serde_json::Value) -> serde_json::Value {
    mcp(
        addr,
        7,
        "tools/call",
        serde_json::json!({"name": name, "arguments": args}),
    )["result"]
        .clone()
}
