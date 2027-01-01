//! Bounded HTTP/1 control listener. Assets are compiled into the executable;
//! no URL is ever used as a filesystem path.
use std::borrow::Cow;
use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use bcore_protocol::control::response_for;
use bcore_protocol::shared::SharedServer;

const WORKERS: usize = 4;
const MAX_HEADER_BYTES: usize = 8192;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
const JSON: &str = "application/json";
const DASHBOARD: &str = include_str!("../dashboard/index.html");
const STYLES: &str = include_str!("../dashboard/admin.css");
const SCRIPT: &str = include_str!("../dashboard/admin.js");

pub fn start(listener: TcpListener, server: SharedServer) -> Vec<thread::JoinHandle<()>> {
    listener.set_nonblocking(true).expect("control listener");
    let listener = Arc::new(listener);
    (0..WORKERS)
        .map(|_| {
            let listener = Arc::clone(&listener);
            let server = Arc::clone(&server);
            thread::Builder::new()
                .name("bcore-control".into())
                .spawn(move || serve(&listener, &server))
                .expect("spawn control worker")
        })
        .collect()
}

fn serve(listener: &TcpListener, server: &SharedServer) {
    while !server.is_shutting_down() {
        match listener.accept() {
            Ok((stream, _)) => {
                if let Err(error) = handle(stream, server) {
                    if !matches!(
                        error.kind(),
                        io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe
                    ) {
                        eprintln!("[BCore] control request: {error}");
                    }
                }
            }
            Err(error) => {
                if error.kind() != io::ErrorKind::WouldBlock {
                    eprintln!("[BCore] control accept: {error}");
                }
                thread::sleep(Duration::from_millis(25));
            }
        }
    }
}

struct Response {
    status: &'static str,
    mime: &'static str,
    body: Cow<'static, str>,
}

impl Response {
    fn error(status: &'static str) -> Self {
        Self {
            status,
            mime: JSON,
            body: format!(r#"{{"error":"{status}"}}"#).into(),
        }
    }

    fn write(&self, stream: &mut TcpStream, head: bool) -> io::Result<()> {
        stream.set_write_timeout(Some(REQUEST_TIMEOUT))?;
        let allow = if self.status == "405 Method Not Allowed" {
            "Allow: GET\r\n"
        } else {
            ""
        };
        write!(stream, "HTTP/1.1 {}\r\nContent-Type: {}; charset=utf-8\r\nContent-Length: {}\r\n\
            {allow}Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\
            Referrer-Policy: no-referrer\r\nCross-Origin-Resource-Policy: same-origin\r\n\
            Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; \
            img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'\r\n\
            Connection: close\r\n\r\n", self.status, self.mime, self.body.len())?;
        if !head {
            stream.write_all(self.body.as_bytes())?;
        }
        Ok(())
    }
}

fn route(method: &str, target: &str, server: &SharedServer) -> Response {
    let path = target.split_once('?').map_or(target, |(path, _)| path);
    let asset = match (method, path) {
        ("GET", "/" | "/admin.html") => Some(("text/html", DASHBOARD)),
        ("GET", "/admin.css") => Some(("text/css", STYLES)),
        ("GET", "/admin.js") => Some(("text/javascript", SCRIPT)),
        _ => None,
    };
    if let Some((mime, body)) = asset {
        return Response {
            status: "200 OK",
            mime,
            body: Cow::Borrowed(body),
        };
    }
    let (status, body) = response_for(method, path, server);
    Response {
        status,
        mime: JSON,
        body: Cow::Owned(body),
    }
}

// A web page served from an unrelated hostname must not become a reader
// of the local roster merely by resolving its host to the loopback adapter.
fn accepts_host(request: &httparse::Request<'_, '_>, local: IpAddr) -> bool {
    let mut hosts = request
        .headers
        .iter()
        .filter(|h| h.name.eq_ignore_ascii_case("Host"));
    let Some(header) = hosts.next() else {
        return request.version == Some(0);
    };
    if hosts.next().is_some() || header.value.is_empty() {
        return false;
    }
    if !local.is_loopback() {
        return true;
    }
    let Ok(host) = std::str::from_utf8(header.value) else {
        return false;
    };
    let name = host.strip_suffix('.').unwrap_or(host);
    host.parse::<SocketAddr>()
        .is_ok_and(|addr| addr.ip() == local)
        || name
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<IpAddr>()
            == Ok(local)
        || name.eq_ignore_ascii_case("localhost")
        || host.split_once(':').is_some_and(|(name, port)| {
            name.eq_ignore_ascii_case("localhost") && port.parse::<u16>().is_ok()
        })
}

fn handle(mut stream: TcpStream, server: &SharedServer) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    let local = stream.local_addr()?.ip();
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    let mut bytes = [0; MAX_HEADER_BYTES];
    let mut used = 0;
    let too_large = "431 Request Header Fields Too Large";
    let timeout = "408 Request Timeout";
    let malformed = "400 Bad Request";
    let error = loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break timeout;
        }
        stream.set_read_timeout(Some(remaining))?;
        match stream.read(&mut bytes[used..]) {
            Ok(0) if used == 0 => return Ok(()),
            Ok(0) => break malformed,
            Ok(n) => used += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                break timeout
            }
            Err(e) => return Err(e),
        }
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut request = httparse::Request::new(&mut headers);
        match request.parse(&bytes[..used]) {
            Ok(httparse::Status::Partial) if used < bytes.len() => continue,
            Ok(httparse::Status::Partial) | Err(httparse::Error::TooManyHeaders) => {
                break too_large
            }
            Err(_) => break malformed,
            Ok(httparse::Status::Complete(_)) => {}
        }
        let (Some(method), Some(target)) = (request.method, request.path) else {
            break malformed;
        };
        if !target.starts_with('/') || !accepts_host(&request, local) {
            break malformed;
        }
        return route(method, target, server).write(&mut stream, method == "HEAD");
    };
    Response::error(error).write(&mut stream, false)
}

#[cfg(test)]
mod tests;
