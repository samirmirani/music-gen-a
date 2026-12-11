//! A hello-world HTTP service on `std::net`.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

/// The raw HTTP/1.1 response for a request line like `GET / HTTP/1.1`.
fn respond(request_line: &str) -> String {
    let mut parts = request_line.split_whitespace();
    let (method, path) = (parts.next(), parts.next());
    let (status, body) = match (method, path) {
        (Some("GET"), Some("/")) => ("200 OK", "hello from SwarmWall\n"),
        (Some(_), Some(_)) => ("404 Not Found", "not found\n"),
        _ => ("400 Bad Request", "bad request\n"),
    };
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_LINE: u64 = 8192;

fn handle(mut stream: TcpStream) -> std::io::Result<()> {
    // A silent client times out instead of holding the connection forever.
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut line = String::new();
    // A timeout or reset counts as no request line: answered 400 below.
    let _ = BufReader::new((&stream).take(MAX_LINE)).read_line(&mut line);
    // No line ending: the client sent more than MAX_LINE bytes or hung up.
    if !line.ends_with('\n') {
        line.clear();
    }
    stream.write_all(respond(&line).as_bytes())?;
    // Close our side, then discard what is left of an over-long request, so
    // closing with unread data does not reset the connection and lose the reply.
    stream.shutdown(std::net::Shutdown::Write)?;
    let _ = std::io::copy(&mut (&stream).take(1 << 20), &mut std::io::sink());
    Ok(())
}

/// Serves each connection on its own thread, so a slow client blocks nobody.
fn serve(listener: TcpListener) {
    for stream in listener.incoming().flatten() {
        std::thread::spawn(move || {
            let _ = handle(stream);
        });
    }
}

fn main() -> std::io::Result<()> {
    let port = std::env::var("PORT").unwrap_or_else(|_| "8080".into());
    let listener = TcpListener::bind(format!("0.0.0.0:{port}"))?;
    println!("listening on :{port}");
    serve(listener);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Starts a server on a free port and returns its address.
    fn start() -> std::net::SocketAddr {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || serve(l));
        addr
    }

    fn ask(addr: std::net::SocketAddr, raw: &[u8]) -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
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
    fn an_over_long_line_gets_400() {
        let a = start();
        let mut raw = b"GET /".to_vec();
        raw.extend(std::iter::repeat_n(b'a', 20_000));
        raw.extend(b" HTTP/1.1\r\n\r\n");
        assert!(ask(a, &raw).starts_with("HTTP/1.1 400"));
    }

    #[test]
    fn a_client_that_hangs_up_silently_gets_400_not_a_hang() {
        let a = start();
        assert!(ask(a, b"").starts_with("HTTP/1.1 400"));
    }

    #[test]
    fn a_silent_connection_does_not_block_the_next_one() {
        let a = start();
        let _idle = TcpStream::connect(a).unwrap();
        assert!(ask(a, b"GET / HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 200 OK"));
    }

    #[test]
    fn root_is_200() {
        assert!(respond("GET / HTTP/1.1").starts_with("HTTP/1.1 200 OK"));
    }

    #[test]
    fn other_paths_are_404() {
        for l in ["GET /x HTTP/1.1", "POST / HTTP/1.1", "GET /\u{0} HTTP/1.1"] {
            assert!(respond(l).starts_with("HTTP/1.1 404"), "{l:?}");
        }
    }

    #[test]
    fn malformed_is_400() {
        for l in ["", "   ", "GET", "\r\n"] {
            assert!(respond(l).starts_with("HTTP/1.1 400"), "{l:?}");
        }
    }

    #[test]
    fn content_length_matches_body() {
        let r = respond("GET / HTTP/1.1");
        let (head, body) = r.split_once("\r\n\r\n").unwrap();
        assert!(head.contains(&format!("Content-Length: {}", body.len())));
    }
}
