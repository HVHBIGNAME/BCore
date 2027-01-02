use super::{client::Packet, Client, Fixture};
use bcore_protocol::protocol::{Packet as Wire, ProtocolVersion};
use std::time::Duration;

fn command(client: &mut Client, text: &str, expected: &[&str]) {
    let chat = Wire::PlaySystemChat.id(client.version);
    let start = client.seen.len();
    client.command(text);
    assert!(
        client.wait(|packets| packets[start..].iter().any(|p| {
            p.id == chat
                && expected
                    .iter()
                    .all(|s| p.body.windows(s.len()).any(|w| w == s.as_bytes()))
        })),
        "{:?}: {text} expected {expected:?}",
        client.version
    );
}

fn events(packets: &[Packet], version: ProtocolVersion) -> impl Iterator<Item = (u8, f32)> + '_ {
    let id = Wire::PlayGameEvent.id(version);
    packets
        .iter()
        .filter(move |p| p.id == id && matches!(p.body[0], 1 | 2 | 7 | 8))
        .map(|p| {
            (
                p.body[0],
                f32::from_be_bytes(p.body[1..].try_into().unwrap()),
            )
        })
}

fn wait_for_storm(client: &mut Client) {
    let version = client.version;
    assert!(
        client.wait(|packets| {
            [7, 8].into_iter().all(|reason| {
                events(packets, version).any(|(id, level)| id == reason && level >= 0.25)
            })
        }),
        "{version:?}: paused 1t storm did not build up"
    );
}

fn check_transition(client: &Client, rising: bool) {
    let mut levels = [0.0_f32; 2];
    let mut previous_rain = 0.0;
    let mut steps = [0; 2];
    let mut switches = 0;
    for (reason, level) in events(&client.seen, client.version) {
        if reason <= 2 {
            // A restarted connection begins with the current weather snapshot.
            if !rising && reason == 1 && steps == [0, 0] {
                continue;
            }
            assert_eq!(reason, if rising { 1 } else { 2 });
            assert_eq!(levels[0] > 0.2, rising);
            assert_eq!(previous_rain > 0.2, !rising);
            switches += 1;
            continue;
        }
        let i = usize::from(reason - 7);
        assert!((0.0..=1.0).contains(&level));
        // The visibility switch can resend both levels. After restart the
        // storm may also continue rising until the clear command is applied.
        if level == levels[i] {
            continue;
        }
        if rising || level < levels[i] {
            let expected = (levels[i] + if rising { 0.01 } else { -0.01 }).clamp(0.0, 1.0);
            assert_eq!(level, expected, "reason {reason} on {:?}", client.version);
            steps[i] += 1;
        } else {
            assert_eq!(steps[i], 0);
        }
        if reason == 7 {
            previous_rain = levels[i];
        }
        levels[i] = level;
    }
    assert_eq!(switches, 1);
    assert!(steps.iter().all(|&n| n >= 20));
}

#[test]
fn paused_storm_reaches_both_players_and_survives_restart_until_cleared() {
    for version in ProtocolVersion::ALL {
        let fixture = Fixture::with_layout(version, |_, _| {});
        let live = fixture.live();
        let mut op = Client::join_version(live.address, "Builder", 1, true, version);
        let mut guest = Client::join_version(live.address, "Guest", 2, true, version);
        command(&mut guest, "weather rain 10s", &["У вас нет прав"]);
        command(
            &mut op,
            "weather clear",
            &["translate", "commands.weather.set.clear"],
        );
        command(
            &mut op,
            "gamerule advance_weather false",
            &["commands.gamerule.set", "advance_weather", "false"],
        );
        op.clear();
        guest.clear();
        command(
            &mut op,
            "weather thunder 1t",
            &["translate", "commands.weather.set.thunder"],
        );
        for client in [&mut op, &mut guest] {
            wait_for_storm(client);
            check_transition(client, true);
        }
        drop((op, guest));
        live.stop();

        let restarted = fixture.live();
        let mut op = Client::join_version(restarted.address, "Builder", 1, true, version);
        let initial: Vec<_> = events(&op.seen, version).take(3).collect();
        assert!(
            matches!(initial.as_slice(), [(1, _), (7, rain), (8, thunder)] if *rain > 0.2 && *thunder > 0.2),
            "{version:?}: {initial:?}"
        );
        command(
            &mut op,
            "gamerule advance_weather",
            &["commands.gamerule.query", "advance_weather", "false"],
        );
        command(
            &mut op,
            "weather clear 1d",
            &["translate", "commands.weather.set.clear"],
        );
        assert!(op.collect(Duration::from_secs(10), |packets| {
            [7, 8]
                .into_iter()
                .all(|reason| events(packets, version).any(|event| event == (reason, 0.0)))
        }));
        check_transition(&op, false);
        op.clear();
        command(
            &mut op,
            "weather rain 10s",
            &["translate", "commands.weather.set.rain"],
        );
        assert!(op.wait(|packets| events(packets, version).any(|(reason, _)| reason == 1)));
        assert!(!events(&op.seen, version).any(|(reason, level)| reason == 8 && level > 0.0));
        drop(op);
        restarted.stop();
    }
}
