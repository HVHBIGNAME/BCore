use std::net::TcpListener;
use std::path::PathBuf;

use bcore_core::version::IMPLEMENTATION_NAME;
use bcore_protocol::protocol::ProtocolVersion;
use bcore_protocol::{
    server,
    shared::{open_shared_server, open_shared_server_26_3},
    world_state::DEFAULT_SEED,
};

mod control;

const USAGE: &str =
    "usage: bcore [--host <addr>] [--port <port>] [--world <directory>] [--seed <i64>] [--protocol <26.2|26.3>] [--view-distance <1..32>] [--control-host <addr>] [--control-port <port>]";

fn main() {
    let options = match parse_args(std::env::args().skip(1)) {
        Ok(Some(options)) => options,
        Ok(None) => {
            println!("{USAGE}");
            return;
        }
        Err(error) => {
            eprintln!("{error}\n{USAGE}");
            std::process::exit(2);
        }
    };
    let mut state = match match options.protocol {
        ProtocolVersion::V26_2 => open_shared_server(&options.world, options.seed),
        ProtocolVersion::V26_3 => open_shared_server_26_3(&options.world, options.seed),
    } {
        Ok(state) => state,
        Err(error) => {
            eprintln!(
                "[{IMPLEMENTATION_NAME}] cannot admit world {}: {error}",
                options.world.display()
            );
            std::process::exit(1);
        }
    };

    std::sync::Arc::get_mut(&mut state)
        .expect("fresh server has no workers")
        .set_view_distance(options.view_distance);
    let listener = match TcpListener::bind((options.host.as_str(), options.port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!(
                "[{IMPLEMENTATION_NAME}] failed to bind {}:{}: {e}",
                options.host, options.port
            );
            std::process::exit(1);
        }
    };
    let control_listener =
        match TcpListener::bind((options.control_host.as_str(), options.control_port)) {
            Ok(listener) => listener,
            Err(e) => {
                eprintln!(
                    "[{IMPLEMENTATION_NAME}] failed to bind control {}:{}: {e}",
                    options.control_host, options.control_port
                );
                std::process::exit(1);
            }
        };

    println!(
        "[{IMPLEMENTATION_NAME}] Minecraft {} (protocol {}) listening on {}",
        options.protocol.minecraft(),
        options.protocol.protocol_id(),
        listener.local_addr().expect("bound Minecraft address")
    );
    println!(
        "[{IMPLEMENTATION_NAME}] world={} seed={}",
        options.world.display(),
        options.seed
    );
    println!(
        "[{IMPLEMENTATION_NAME}] read-only dashboard: http://{}/ (/health, /metrics, /players, /runtime)",
        control_listener.local_addr().expect("bound control address")
    );
    println!(
        "[{IMPLEMENTATION_NAME}] реалистичный террейн + чат + команды + сохранение мира; блоки/инвентарь/сущности — в работе."
    );

    bcore_protocol::console::start(state.clone());
    let control_workers = control::start(control_listener, state.clone());
    match options.protocol {
        ProtocolVersion::V26_2 => server::run_with_state(listener, state),
        ProtocolVersion::V26_3 => server::run_with_state_26_3(listener, state),
    }
    for worker in control_workers {
        if worker.join().is_err() {
            eprintln!("[{IMPLEMENTATION_NAME}] control worker panicked during shutdown");
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Options {
    host: String,
    port: u16,
    world: PathBuf,
    seed: i64,
    protocol: ProtocolVersion,
    view_distance: i32,
    control_host: String,
    control_port: u16,
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Option<Options>, String> {
    let mut options = Options {
        host: "0.0.0.0".into(),
        port: 25565,
        world: PathBuf::from("world-26.3"),
        seed: DEFAULT_SEED,
        protocol: ProtocolVersion::V26_3,
        view_distance: bcore_protocol::world::VIEW_DISTANCE,
        control_host: "127.0.0.1".into(),
        control_port: 25575,
    };
    let mut world_explicit = false;
    let mut args = args.into_iter();
    while let Some(argument) = args.next() {
        if matches!(argument.as_str(), "--help" | "-h") {
            return Ok(None);
        }
        if !matches!(
            argument.as_str(),
            "--host"
                | "--port"
                | "--world"
                | "--seed"
                | "--protocol"
                | "--view-distance"
                | "--control-host"
                | "--control-port"
        ) {
            return Err(format!("unknown argument: {argument}"));
        }
        let value = args
            .next()
            .ok_or_else(|| format!("missing value for {argument}"))?;
        if value.starts_with("--") {
            return Err(format!("missing value for {argument}"));
        }
        match argument.as_str() {
            "--host" => {
                if value.is_empty() {
                    return Err("--host must not be empty".into());
                }
                options.host = value;
            }
            "--port" => {
                options.port = value
                    .parse()
                    .map_err(|_| format!("invalid port: {value}"))?;
            }
            "--world" => {
                if value.is_empty() {
                    return Err("--world must not be empty".into());
                }
                options.world = PathBuf::from(value);
                world_explicit = true;
            }
            "--protocol" => {
                options.protocol = match value.as_str() {
                    "26.2" => ProtocolVersion::V26_2,
                    "26.3" => ProtocolVersion::V26_3,
                    _ => return Err(format!("invalid protocol version: {value}")),
                };
            }
            "--seed" => {
                options.seed = value
                    .parse()
                    .map_err(|_| format!("invalid seed: {value}"))?;
            }
            "--view-distance" => {
                options.view_distance = value
                    .parse::<i32>()
                    .ok()
                    .filter(|d| (1..=bcore_protocol::world::VIEW_DISTANCE).contains(d))
                    .ok_or_else(|| format!("invalid view distance: {value}"))?;
            }
            "--control-host" => {
                if value.is_empty() {
                    return Err("--control-host must not be empty".into());
                }
                options.control_host = value;
            }
            "--control-port" => {
                options.control_port = value
                    .parse()
                    .map_err(|_| format!("invalid control port: {value}"))?;
            }
            _ => unreachable!("validated option"),
        }
    }
    if !world_explicit {
        options.world = PathBuf::from(match options.protocol {
            ProtocolVersion::V26_2 => "world-26.2",
            ProtocolVersion::V26_3 => "world-26.3",
        });
    }
    Ok(Some(options))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_use_the_26_3_runtime_and_separate_world() {
        let options = parse_args(Vec::new()).unwrap().unwrap();
        assert_eq!(options.world, PathBuf::from("world-26.3"));
        assert_eq!(options.protocol, ProtocolVersion::V26_3);
        assert_eq!(options.view_distance, 32);
        assert_eq!(options.seed, DEFAULT_SEED);
        assert_eq!(options.control_host, "127.0.0.1");
        assert_eq!(options.control_port, 25575);
    }

    #[test]
    fn explicit_world_and_signed_seed_are_parsed_without_io() {
        let args = [
            "--host",
            "127.0.0.1",
            "--port",
            "0",
            "--world",
            "isolated world",
            "--seed",
            "-42",
            "--view-distance",
            "2",
        ];
        let options = parse_args(args.into_iter().map(String::from))
            .unwrap()
            .unwrap();
        assert_eq!(options.host, "127.0.0.1");
        assert_eq!(options.port, 0);
        assert_eq!(options.world, PathBuf::from("isolated world"));
        assert_eq!(options.seed, -42);
        assert_eq!(options.view_distance, 2);
        assert_eq!(options.protocol, ProtocolVersion::V26_3);
    }

    #[test]
    fn protocol_selection_uses_separate_default_worlds() {
        let legacy = parse_args(["--protocol".into(), "26.2".into()])
            .unwrap()
            .unwrap();
        assert_eq!(legacy.protocol, ProtocolVersion::V26_2);
        assert_eq!(legacy.world, PathBuf::from("world-26.2"));
        let current = parse_args(["--protocol".into(), "26.3".into()])
            .unwrap()
            .unwrap();
        assert_eq!(current.protocol, ProtocolVersion::V26_3);
        assert_eq!(current.world, PathBuf::from("world-26.3"));
        assert!(parse_args(["--protocol".into(), "26.4".into()]).is_err());
    }

    #[test]
    fn invalid_or_missing_arguments_are_errors() {
        for args in [
            vec!["--seed"],
            vec!["--port", "65536"],
            vec!["--view-distance", "0"],
            vec!["--view-distance", "33"],
            vec!["--seed", "no"],
            vec!["--world", "--seed"],
            vec!["--other"],
        ] {
            assert!(parse_args(args.into_iter().map(String::from)).is_err());
        }
    }
}
