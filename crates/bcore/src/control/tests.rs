use super::*;
use bcore_protocol::shared::new_shared_server_26_3;
use std::net::Shutdown;

struct Live {
    address: SocketAddr,
    server: SharedServer,
    workers: Vec<thread::JoinHandle<()>>,
}

impl Live {
    fn new() -> Self {
        let server = new_shared_server_26_3();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let workers = start(listener, server.clone());
        Self {
            address,
            server,
            workers,
        }
    }

    fn request(&self, bytes: &str) -> String {
        let mut socket = TcpStream::connect(self.address).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        socket.write_all(bytes.as_bytes()).unwrap();
        socket.shutdown(Shutdown::Write).unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).unwrap();
        response
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.server.request_shutdown();
        for worker in self.workers.drain(..) {
            worker.join().unwrap();
        }
    }
}

#[test]
fn dashboard_and_api_share_a_listener_and_serve_exact_bytes() {
    let live = Live::new();
    let state = &live.server;
    state.join("Лиса", [1; 16]);
    for (path, mime, expected) in [
        ("/", "text/html", DASHBOARD),
        ("/admin.html", "text/html", DASHBOARD),
        ("/admin.css", "text/css", STYLES),
        ("/admin.js", "text/javascript", SCRIPT),
        ("/players", JSON, r#"{"players":["Лиса"]}"#),
        (
            "/health",
            JSON,
            r#"{"status":"ok","minecraft":"26.3","protocol":777}"#,
        ),
        (
            "/metrics",
            JSON,
            &*bcore_protocol::control::metrics_json(state),
        ),
        (
            "/runtime?refresh=1",
            JSON,
            &*response_for("GET", "/runtime", state).1,
        ),
    ] {
        let data = live.request(&format!(
            "GET {path} HTTP/1.1\r\nHost: {}\r\n\r\n",
            live.address
        ));
        let (head, body) = data.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(head.contains(&format!("Content-Type: {mime}; charset=utf-8")));
        assert!(head.contains(&format!("Content-Length: {}\r\n", body.len())));
        assert!(head.contains("Cache-Control: no-store") && head.contains("Connection: close"));
        assert!(
            head.contains("connect-src 'self'") && !head.contains("Access-Control-Allow-Origin")
        );
        assert_eq!(body, expected, "{path}");
    }
}

#[test]
fn partial_headers_do_not_dispatch_or_prevent_a_second_connection() {
    let live = Live::new();
    let mut socket = TcpStream::connect(live.address).unwrap();
    socket.write_all(b"GET /play").unwrap();
    socket
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let err = socket.read(&mut [0]).unwrap_err();
    assert!(matches!(
        err.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    ));
    let other = live.request("GET /health HTTP/1.0\r\n\r\n");
    assert!(other.starts_with("HTTP/1.1 200 OK"));
    socket
        .write_all(b"ers HTTP/1.1\r\nHost: localhost:25575\r\n\r\n")
        .unwrap();
    socket.set_read_timeout(Some(REQUEST_TIMEOUT)).unwrap();
    let mut data = String::new();
    socket.read_to_string(&mut data).unwrap();
    assert!(data.ends_with(r#"{"players":[]}"#));
}

#[test]
fn reject_incomplete_oversize_or_misaddressed_requests_without_serving_data() {
    let live = Live::new();
    for request in [
        "GET /health HTTP/1.1\r\nHost: localhost\r\n",
        "GET /runtime HTTP/1.1\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: elsewhere.test\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: localhost\r\nHost: localhost\r\n\r\n",
        "GET / HTTP/invalid\r\n\r\n",
    ] {
        assert!(live
            .request(request)
            .starts_with("HTTP/1.1 400 Bad Request"));
    }
    let mut oversized = "GET / HTTP/1.1\r\nHost: localhost\r\nX-Fill: ".to_string();
    oversized.push_str(&"a".repeat(MAX_HEADER_BYTES - oversized.len()));
    assert!(live.request(&oversized).starts_with("HTTP/1.1 431 "));
    assert!(live
        .request("GET /private HTTP/1.0\r\n\r\n")
        .starts_with("HTTP/1.1 404 "));
}

#[test]
fn methods_other_than_get_are_rejected_for_assets_and_data() {
    let live = Live::new();
    for (method, path) in [
        ("POST", "/"),
        ("OPTIONS", "/admin.js"),
        ("PUT", "/runtime"),
        ("HEAD", "/health"),
    ] {
        let data = live.request(&format!("{method} {path} HTTP/1.0\r\n\r\n"));
        let (head, body) = data.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("HTTP/1.1 405 Method Not Allowed"));
        assert!(head.contains("Allow: GET"));
        assert_eq!(body.is_empty(), method == "HEAD");
    }
}
