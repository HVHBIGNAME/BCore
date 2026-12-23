use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;
use std::time::Duration;

use bcore_protocol::shared::SharedServer;

pub fn start(listener: TcpListener, server: SharedServer) {
    listener
        .set_nonblocking(true)
        .expect("configure control listener as nonblocking");
    thread::Builder::new()
        .name("bcore-control".into())
        .spawn(move || {
            while !server.is_shutting_down() {
                let stream = match listener.accept() {
                    Ok((stream, _)) => Ok(stream),
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(50));
                        continue;
                    }
                    Err(error) => Err(error),
                };
                if server.is_shutting_down() {
                    break;
                }
                match stream {
                    Ok(stream) => {
                        let server = server.clone();
                        let _ = thread::Builder::new()
                            .name("bcore-control-request".into())
                            .spawn(move || handle(stream, &server));
                    }
                    Err(error) => eprintln!("[BCore] control accept error: {error}"),
                }
            }
        })
        .expect("spawn control worker");
}

fn handle(mut stream: TcpStream, server: &SharedServer) {
    let mut request = [0; 4096];
    let Ok(size) = stream.read(&mut request) else {
        return;
    };
    let request = String::from_utf8_lossy(&request[..size]);
    let Some((method, path)) = request.lines().next().and_then(|line| {
        let mut parts = line.split_whitespace();
        Some((parts.next()?, parts.next()?))
    }) else {
        return;
    };
    let (status, body) = response_for(method, path, server);
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
}

fn response_for(method: &str, path: &str, server: &SharedServer) -> (&'static str, String) {
    if method != "GET" {
        (
            "405 Method Not Allowed",
            r#"{"error":"GET required"}"#.into(),
        )
    } else {
        match path {
            "/health" => {
                let version = server.world().version();
                (
                    "200 OK",
                    format!(
                        r#"{{"status":"ok","minecraft":"{}","protocol":{}}}"#,
                        version.minecraft(),
                        version.protocol_version()
                    ),
                )
            }
            "/metrics" => (
                "200 OK",
                format!(
                    r#"{{"players":{},"view_distance":{},"shutting_down":{}}}"#,
                    server.player_count(),
                    server.view_distance(),
                    server.is_shutting_down()
                ),
            ),
            "/players" => {
                let players = server
                    .player_names()
                    .into_iter()
                    .map(|name| format!("\"{}\"", json_escape(&name)))
                    .collect::<Vec<_>>()
                    .join(",");
                ("200 OK", format!("{{\"players\":[{players}]}}"))
            }
            _ => ("404 Not Found", r#"{"error":"not found"}"#.into()),
        }
    }
}

fn json_escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\r', "\\r")
        .replace('\n', "\\n")
}

#[cfg(test)]
mod tests {
    use super::{json_escape, response_for};
    use bcore_protocol::shared::new_shared_server;

    #[test]
    fn player_names_are_json_escaped() {
        assert_eq!(json_escape("a\\b\"c\n"), "a\\\\b\\\"c\\n");
    }

    #[test]
    fn control_contract_is_read_only_and_explicit() {
        let server = new_shared_server();
        assert!(response_for("GET", "/health", &server).0.starts_with("200"));
        assert!(response_for("GET", "/metrics", &server)
            .0
            .starts_with("200"));
        assert!(response_for("GET", "/players", &server)
            .0
            .starts_with("200"));
        assert_eq!(response_for("GET", "/unknown", &server).0, "404 Not Found");
        assert_eq!(
            response_for("POST", "/health", &server).0,
            "405 Method Not Allowed"
        );
    }
}
