//! A small HTTP/1.1 server on `std::net`: one thread per connection, one
//! request per connection, bounded reads.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

pub const TIMEOUT: Duration = Duration::from_secs(10);
pub const MAX_LINE: usize = 8192;
pub const MAX_HEADERS: usize = 64 * 1024;
pub const MAX_BODY: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub method: String,
    /// The path without the query string.
    pub path: String,
    pub query: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
    pub fn param(&self, name: &str) -> Option<String> {
        self.query
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .find(|(k, _)| *k == name)
            .map(|(_, v)| url_decode(v))
    }
}

pub fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
                {
                    Ok(v) => {
                        out.push(v);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Response {
    pub status: u16,
    pub ctype: &'static str,
    pub body: Vec<u8>,
    pub headers: Vec<(String, String)>,
}

impl Response {
    pub fn new(status: u16, ctype: &'static str, body: impl Into<Vec<u8>>) -> Response {
        Response {
            status,
            ctype,
            body: body.into(),
            headers: vec![],
        }
    }
    pub fn text(status: u16, body: &str) -> Response {
        Response::new(status, "text/plain; charset=utf-8", format!("{body}\n"))
    }
    pub fn json(status: u16, v: &serde_json::Value) -> Response {
        Response::new(status, "application/json", v.to_string())
    }
    pub fn with_header(mut self, k: &str, v: &str) -> Response {
        self.headers.push((k.into(), v.into()));
        self
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let reason = match self.status {
            200 => "OK",
            202 => "Accepted",
            204 => "No Content",
            400 => "Bad Request",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            411 => "Length Required",
            413 => "Payload Too Large",
            422 => "Unprocessable Entity",
            500 => "Internal Server Error",
            _ => "Status",
        };
        let mut head = format!(
            "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n",
            self.status,
            self.ctype,
            self.body.len()
        );
        for (k, v) in &self.headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str("\r\n");
        let mut out = head.into_bytes();
        out.extend_from_slice(&self.body);
        out
    }
}

/// Reads one request. `Err` carries the response to send instead.
pub fn read_request(stream: &TcpStream) -> Result<Request, Response> {
    let bad = |m: &str| Response::text(400, &format!("bad request: {m}"));
    let mut r = BufReader::new(stream.take((MAX_HEADERS + MAX_BODY + MAX_LINE) as u64));
    let mut line = String::new();
    let _ = (&mut r).take(MAX_LINE as u64).read_line(&mut line);
    if !line.ends_with('\n') {
        return Err(bad("no request line"));
    }
    let mut parts = line.split_whitespace();
    let (Some(method), Some(target), Some(_ver)) = (parts.next(), parts.next(), parts.next())
    else {
        return Err(bad("malformed request line"));
    };
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut headers = Vec::new();
    let mut total = 0;
    loop {
        let mut h = String::new();
        let n = (&mut r)
            .take(MAX_LINE as u64)
            .read_line(&mut h)
            .unwrap_or(0);
        total += n;
        if n == 0 || total > MAX_HEADERS || !h.ends_with('\n') {
            return Err(bad("headers too long or cut off"));
        }
        let h = h.trim_end_matches(['\r', '\n']);
        if h.is_empty() {
            break;
        }
        let Some((k, v)) = h.split_once(':') else {
            return Err(bad("malformed header"));
        };
        headers.push((k.trim().to_string(), v.trim().to_string()));
    }
    let mut req = Request {
        method: method.to_string(),
        path: path.to_string(),
        query: query.to_string(),
        headers,
        body: Vec::new(),
    };
    if req.header("transfer-encoding").is_some() {
        return Err(Response::text(411, "send a Content-Length, not chunked"));
    }
    if let Some(cl) = req.header("content-length") {
        let n: usize = cl.parse().map_err(|_| bad("bad Content-Length"))?;
        if n > MAX_BODY {
            return Err(Response::text(413, "body too large"));
        }
        let mut body = vec![0; n];
        r.read_exact(&mut body).map_err(|_| bad("body cut off"))?;
        req.body = body;
    }
    Ok(req)
}

pub fn handle(
    mut stream: TcpStream,
    app: &(dyn Fn(&Request) -> Response + Sync),
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(Duration::from_secs(60)))?;
    let resp = match read_request(&stream) {
        Ok(req) => app(&req),
        Err(resp) => resp,
    };
    stream.write_all(&resp.to_bytes())?;
    // Close our side, then discard what is left of an over-long request, so
    // closing with unread data does not reset the connection and lose the reply.
    stream.shutdown(std::net::Shutdown::Write)?;
    let _ = std::io::copy(&mut (&stream).take(1 << 20), &mut std::io::sink());
    Ok(())
}

/// Serves each connection on its own thread, so a slow client blocks nobody.
pub fn serve(
    listener: TcpListener,
    app: std::sync::Arc<dyn Fn(&Request) -> Response + Send + Sync>,
) {
    for stream in listener.incoming().flatten() {
        let app = app.clone();
        std::thread::spawn(move || {
            let _ = handle(stream, &*app);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn start() -> std::net::SocketAddr {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let app: Arc<dyn Fn(&Request) -> Response + Send + Sync> = Arc::new(|r: &Request| {
            if r.path == "/" && r.method == "GET" {
                Response::text(200, "hello")
            } else if r.path == "/echo" {
                Response::new(200, "text/plain", r.body.clone())
            } else {
                Response::text(404, "not found")
            }
        });
        std::thread::spawn(move || serve(l, app));
        addr
    }

    pub fn ask(addr: std::net::SocketAddr, raw: &[u8]) -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let _ = s.write_all(raw);
        let _ = s.shutdown(std::net::Shutdown::Write);
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn a_real_connection_gets_200_and_404() {
        let a = start();
        assert!(ask(a, b"GET / HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 200 OK"));
        assert!(ask(a, b"GET /x HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404"));
    }

    #[test]
    fn bodies_are_read_by_content_length() {
        let a = start();
        let r = ask(
            a,
            b"POST /echo HTTP/1.1\r\nContent-Length: 5\r\n\r\nhello-extra",
        );
        assert!(r.ends_with("hello"), "{r}");
        assert!(
            ask(a, b"POST /echo HTTP/1.1\r\nContent-Length: 50\r\n\r\nshort")
                .starts_with("HTTP/1.1 400")
        );
        assert!(
            ask(a, b"POST /echo HTTP/1.1\r\nContent-Length: x\r\n\r\n").starts_with("HTTP/1.1 400")
        );
        assert!(ask(
            a,
            b"POST /echo HTTP/1.1\r\nContent-Length: 99999999999\r\n\r\n"
        )
        .starts_with("HTTP/1.1 413"));
        assert!(ask(
            a,
            b"POST /echo HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n"
        )
        .starts_with("HTTP/1.1 411"));
    }

    #[test]
    fn an_over_long_line_gets_400() {
        let a = start();
        let mut raw = b"GET /".to_vec();
        raw.extend(std::iter::repeat_n(b'a', 20_000));
        raw.extend(b" HTTP/1.1\r\n\r\n");
        assert!(ask(a, &raw).starts_with("HTTP/1.1 400"));
        let mut raw = b"GET / HTTP/1.1\r\nX: ".to_vec();
        raw.extend(std::iter::repeat_n(b'a', 20_000));
        raw.extend(b"\r\n\r\n");
        assert!(ask(a, &raw).starts_with("HTTP/1.1 400"));
    }

    #[test]
    fn malformed_and_silent_clients_get_400_not_a_hang() {
        let a = start();
        for raw in [
            &b""[..],
            b"GET\r\n\r\n",
            b"GET / HTTP/1.1\r\nnocolon\r\n\r\n",
            b"GET / HTTP/1.1\r\n",
        ] {
            assert!(ask(a, raw).starts_with("HTTP/1.1 400"), "{raw:?}");
        }
    }

    #[test]
    fn a_silent_connection_does_not_block_the_next_one() {
        let a = start();
        let _idle = TcpStream::connect(a).unwrap();
        assert!(ask(a, b"GET / HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 200 OK"));
    }

    #[test]
    fn content_length_matches_body() {
        let r = String::from_utf8(Response::text(200, "hi").to_bytes()).unwrap();
        let (head, body) = r.split_once("\r\n\r\n").unwrap();
        assert!(head.contains(&format!("Content-Length: {}", body.len())));
    }

    #[test]
    fn url_decoding() {
        let cases = [
            ("a+b", "a b"),
            ("%41%42", "AB"),
            ("%", "%"),
            ("%4", "%4"),
            ("%zz", "%zz"),
            ("%E2%9C%93", "✓"),
            ("%ff", "\u{fffd}"),
            ("", ""),
        ];
        for (i, o) in cases {
            assert_eq!(url_decode(i), o, "{i}");
        }
        let r = Request {
            method: "GET".into(),
            path: "/".into(),
            query: "a=1&b=x%20y&c".into(),
            headers: vec![],
            body: vec![],
        };
        assert_eq!(r.param("b").as_deref(), Some("x y"));
        assert_eq!(r.param("c"), None);
        assert_eq!(r.param("z"), None);
    }
}
