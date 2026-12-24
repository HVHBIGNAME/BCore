//! Read-only status/health JSON shared by the HTTP control API and the FFI boundary.

use crate::shared::SharedServer;

/// JSON response body for a read-only control request.
pub fn response_for(method: &str, path: &str, server: &SharedServer) -> (&'static str, String) {
    if method != "GET" {
        return (
            "405 Method Not Allowed",
            r#"{"error":"GET required"}"#.into(),
        );
    }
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

pub fn health_json(server: &SharedServer) -> String {
    response_for("GET", "/health", server).1
}

pub fn metrics_json(server: &SharedServer) -> String {
    response_for("GET", "/metrics", server).1
}

pub fn players_json(server: &SharedServer) -> String {
    response_for("GET", "/players", server).1
}

pub fn json_escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\r', "\\r")
        .replace('\n', "\\n")
}

#[cfg(test)]
mod tests {
    use super::{json_escape, response_for};
    use crate::shared::new_shared_server;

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
