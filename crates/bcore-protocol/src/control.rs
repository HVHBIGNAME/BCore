//! Read-only status/health JSON shared by the HTTP control API and the FFI boundary.

use crate::shared::SharedServer;
use serde_json::json;

const STALLED_MS: u64 = 2500;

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
        "/players" => (
            "200 OK",
            json!({"players": server.player_names()}).to_string(),
        ),
        "/runtime" => ("200 OK", runtime_json(server)),
        _ => ("404 Not Found", r#"{"error":"not found"}"#.into()),
    }
}

/// One read per dashboard refresh. A roster change between requests cannot
/// give the browser a count inconsistent with the list of names.
fn runtime_json(server: &SharedServer) -> String {
    let world = server.world();
    let version = world.version();
    let ticks = server.ticks.snapshot();
    let status = runtime_status(
        server.is_shutting_down(),
        ticks.last_tick_age_ms,
        ticks.uptime_ms,
    );
    json!({
        "status": status,
        "minecraft": version.minecraft(),
        "protocol": version.protocol_version(),
        "data_version": version.data_version(),
        "view_distance": server.view_distance(),
        "difficulty": server.difficulty() as u8,
        "day_time": server.clock_snapshot().overworld_time.rem_euclid(crate::gameplay::TICKS_PER_DAY),
        "players": server.player_names(),
        "max_players": crate::join::MAX_PLAYERS,
        "chunks": {"cached": world.cached_payloads(), "pending": world.pending_payloads()},
        "ticks": ticks,
    }).to_string()
}

fn runtime_status(stopping: bool, age: Option<u64>, uptime: Option<u64>) -> &'static str {
    if stopping {
        "stopping"
    } else if age.or(uptime).is_some_and(|ms| ms >= STALLED_MS) {
        "stalled"
    } else if age.is_none() {
        "starting"
    } else {
        "running"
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
    let encoded = serde_json::to_string(value).expect("string JSON");
    encoded[1..encoded.len() - 1].to_owned()
}

#[cfg(test)]
mod tests {
    use super::{json_escape, response_for};
    use crate::shared::{new_shared_server, new_shared_server_26_3, SharedServer};
    use serde_json::{json, Value};

    fn runtime(server: &SharedServer) -> Value {
        let (status, body) = response_for("GET", "/runtime", server);
        assert_eq!(status, "200 OK");
        serde_json::from_str(&body).unwrap()
    }

    #[test]
    fn player_names_are_json_escaped() {
        assert_eq!(json_escape("a\\b\"c\n"), "a\\\\b\\\"c\\n");
        assert_eq!(json_escape("\0\t"), "\\u0000\\t");
    }

    #[test]
    fn startup_and_delayed_ticks_are_distinct_from_shutdown() {
        use super::runtime_status as status;
        assert_eq!(status(false, None, None), "starting");
        assert_eq!(status(false, None, Some(2499)), "starting");
        assert_eq!(status(false, None, Some(2500)), "stalled");
        assert_eq!(status(false, Some(2499), Some(9000)), "running");
        assert_eq!(status(false, Some(2500), Some(9000)), "stalled");
        assert_eq!(status(true, Some(9000), Some(9000)), "stopping");
    }

    #[test]
    fn runtime_snapshot_is_versioned_read_only_and_names_are_not_markup() {
        for (server, version, protocol, data) in [
            (new_shared_server(), "26.2", 776, 4903),
            (new_shared_server_26_3(), "26.3", 777, 5023),
        ] {
            let name = "Z\"\0\t\n<Я>";
            let handle = server.join(name, [1; 16]);
            server.join("Anna", [2; 16]);
            server.set_day_time(-1);
            let before = server.clock_snapshot();
            let outbox = handle.outbox.len();
            let response = runtime(&server);
            assert_eq!(response["status"], "starting");
            assert_eq!(response["minecraft"], version);
            assert_eq!(response["protocol"], protocol);
            assert_eq!(response["data_version"], data);
            assert_eq!(response["day_time"], 23999);
            assert_eq!(
                response["ticks"],
                json!({"total_ticks":0,"uptime_ms":null,"last_tick_age_ms":null,"history":[]})
            );
            assert_eq!(response["chunks"], json!({"cached":0,"pending":0}));
            let players: Value = serde_json::from_str(&super::players_json(&server)).unwrap();
            assert_eq!(response["players"], json!(["Anna", name]));
            assert_eq!(response["players"], players["players"]);
            assert_eq!(before, server.clock_snapshot());
            assert_eq!(outbox, handle.outbox.len());
            server.leave(handle.id);
            server.request_shutdown();
            assert_eq!(runtime(&server)["players"], json!(["Anna"]));
            assert_eq!(runtime(&server)["status"], "stopping");
        }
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
