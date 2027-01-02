use super::*;
use crate::packet::read_frame;
use crate::protocol_26_3::translate_outbound_play_packet_26_2_to_26_3;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

fn snapshot(weather: Weather) -> Value {
    json!([
        weather.clear,
        weather.rain,
        weather.thunder,
        weather.raining,
        weather.thundering,
        weather.rain_level.to_bits(),
        weather.thunder_level.to_bits()
    ])
}

#[test]
fn replay_native_commands_ticks_and_packets() {
    let bytes = include_bytes!("../../../data/weather_26_3.json");
    assert_eq!(
        format!("{:x}", Sha256::digest(bytes)),
        "4bc18124d71506ac8b7c14c724b7dc8a00f8259b5ab0b72aeb51932dc01ff36e"
    );
    let fixture: Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!(fixture["schema"], "bcore.weather.v1");
    assert_eq!(fixture["repeat_matches"], true);
    assert_eq!(
        fixture["26.2"]["jar_sha256"],
        bcore_registry::SERVER_JAR_SHA256
    );
    assert_eq!(
        fixture["26.3"]["jar_sha256"],
        bcore_registry::SERVER_JAR_SHA256_26_3
    );
    let rules = &fixture["rules"];
    let seed = rules["seed"].as_i64().unwrap();
    let mut weather = Weather::default();
    assert_eq!(snapshot(weather), rules["initial"]);
    for row in rules["commands"].as_array().unwrap() {
        let args = row[0].as_str().unwrap();
        assert_eq!(snapshot(weather), row[3], "before {args}");
        match WeatherCommand::parse(args) {
            Ok(command) => {
                assert_eq!(row[1], command.duration.unwrap_or(-1), "{args}");
                assert_eq!(row[2], json!([[command.key(), true]]), "{args}");
                weather.apply(command, seed);
            }
            Err(error) => {
                assert_eq!(row[1], error, "{args}");
                assert_eq!(row[2], json!([]), "{args}");
            }
        }
        assert_eq!(snapshot(weather), row[4], "after {args}");
    }

    let mut weather = Weather::default();
    for row in rules["ticks"].as_array().unwrap() {
        let tick = row[0].to_string();
        let args = row[2].as_str().unwrap();
        if !args.is_empty() {
            weather.apply(WeatherCommand::parse(args).unwrap(), seed);
        }
        let frames = weather.tick(row[1].as_bool().unwrap(), seed);
        assert_eq!(snapshot(weather), row[3], "tick {tick}");
        let mut input = frames.as_slice();
        let mut batches = [Vec::new(), Vec::new()];
        while !input.is_empty() {
            let (id, body) = read_frame(&mut input).unwrap();
            let translated = translate_outbound_play_packet_26_2_to_26_3(id, &body).unwrap();
            for (batch, (id, body)) in batches.iter_mut().zip([(id, body), translated]) {
                let hex: String = body.iter().map(|b| format!("{b:02x}")).collect();
                batch.push(json!([id, hex]));
            }
        }
        for (version, batch) in ["26.2", "26.3"].into_iter().zip(batches) {
            let expected = fixture[version]["packets"][&tick]
                .as_array()
                .map_or(&[][..], Vec::as_slice);
            assert_eq!(batch, expected, "{version} tick {tick}");
        }
    }
}

#[test]
fn login_uses_visible_rain_and_effective_thunder() {
    let mut weather = Weather {
        raining: true,
        rain_level: 0.2,
        thunder_level: 0.5,
        ..Weather::default()
    };
    assert!(weather.login().is_empty());
    weather.raining = false;
    weather.rain_level = 0.5;
    assert_eq!(
        weather.login(),
        [
            encode_game_state_change(1, 0.0),
            encode_game_state_change(7, 0.5),
            encode_game_state_change(8, 0.25),
        ]
        .concat()
    );
}
