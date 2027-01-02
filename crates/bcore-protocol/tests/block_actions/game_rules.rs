use super::{Client, Fixture};
use bcore_protocol::packet::{read_string, read_varint};
use bcore_protocol::protocol::{Packet as Wire, ProtocolVersion};

fn login_flags(client: &Client) -> [u8; 3] {
    let login = client
        .seen
        .iter()
        .find(|p| p.id == Wire::PlayLogin.id(client.version))
        .unwrap();
    // Both versions share the prefix through limited crafting.
    let mut body = &login.body[5..]; // entity id, hardcore
    for _ in 0..read_varint(&mut body).unwrap() {
        read_string(&mut body, 32767).unwrap();
    }
    for _ in 0..3 {
        read_varint(&mut body).unwrap(); // max players, view and simulation distances
    }
    body[..3].try_into().unwrap()
}

fn command(client: &mut Client, args: &str, expected: &[&str]) {
    let chat = Wire::PlaySystemChat.id(client.version);
    client.clear();
    client.command(&format!("gamerule {args}"));
    assert!(
        client.wait(|packets| packets.iter().any(|p| {
            p.id == chat
                && expected
                    .iter()
                    .all(|s| p.body.windows(s.len()).any(|w| w == s.as_bytes()))
        })),
        "{:?}: gamerule {args} expected {expected:?}",
        client.version
    );
}

#[test]
fn feedback_follows_tick_order_without_silencing_errors_or_messages() {
    for version in ProtocolVersion::ALL {
        let fixture = Fixture::with_layout(version, |_, _| {});
        let live = fixture.live();
        let mut op = Client::join_version(live.address, "Builder", 1, true, version);
        let mut guest = Client::join_version(live.address, "Guest", 2, true, version);
        let chat = Wire::PlaySystemChat.id(version);
        let has = |body: &[u8], key: &str| body.windows(key.len()).any(|s| s == key.as_bytes());
        // Drain the join notice and wait for the operator's first tick before
        // counting the replies in the batch below.
        command(
            &mut op,
            "send_command_feedback",
            &["commands.gamerule.query", "true"],
        );
        op.clear();
        guest.clear();
        for line in [
            "gamerule send_command_feedback false",
            "gamerule send_command_feedback false",
            "gamerule keep_inventory",
            "gamerule immediate_respawn true",
            "list",
            "help",
            "banlist",
            "time set midnight",
            "give @s bread 3",
            "gamerule keep_inventory invalid",
            "msg Guest still-visible",
            "gamerule send_command_feedback true",
        ] {
            op.command(line);
        }
        assert!(op.wait(|ps| ps.iter().any(|p| p.id == chat
            && has(&p.body, "commands.gamerule.set")
            && has(&p.body, "send_command_feedback")
            && has(&p.body, "true"))));
        let messages: Vec<_> = op.seen.iter().filter(|p| p.id == chat).collect();
        let count = |s| messages.iter().filter(|p| has(&p.body, s)).count();
        assert_eq!(count("commands.gamerule.set"), 1);
        assert_eq!(
            count("commands.gamerule.not_set"),
            usize::from(version == ProtocolVersion::V26_3)
        );
        assert_eq!(count("Укажите true"), 1);
        assert_eq!(count("still-visible"), 1);
        assert_eq!(messages.len(), 3 + count("commands.gamerule.not_set"));
        assert!(guest.wait(|ps| {
            ps.iter()
                .any(|p| p.id == chat && has(&p.body, "still-visible"))
                && ps.iter().any(|p| {
                    p.id == Wire::PlayGameEvent.id(version) && p.body == [11, 63, 128, 0, 0]
                })
        }));
        op.clear();
        op.command("data get entity @s");
        assert!(op.wait(|ps| ps
            .iter()
            .any(|p| p.id == chat && has(&p.body, "minecraft:bread"))));
        live.stop();
    }
}

#[test]
fn gamerule_permissions_validation_and_persistence() {
    for version in ProtocolVersion::ALL {
        let fixture = Fixture::with_layout(version, |_, _| {});
        let live = fixture.live();
        let mut guest = Client::join_version(live.address, "Guest", 2, true, version);
        let mut op = Client::join_version(live.address, "Builder", 1, true, version);
        for args in ["random_tick_speed", "random_tick_speed 7"] {
            command(&mut guest, args, &["У вас нет прав"]);
        }
        command(
            &mut op,
            "random_tick_speed",
            &["commands.gamerule.query", "random_tick_speed", "3"],
        );
        command(
            &mut op,
            "minecraft:random_tick_speed 17",
            &["commands.gamerule.set", "random_tick_speed", "17"],
        );
        command(&mut op, "random_tick_speed -1", &["Укажите целое число"]);
        let query = ["commands.gamerule.query", "random_tick_speed", "17"];
        command(&mut op, "random_tick_speed", &query);
        drop((guest, op));
        live.stop();

        let restarted = fixture.live();
        let mut op = Client::join_version(restarted.address, "Builder", 1, true, version);
        command(&mut op, "random_tick_speed", &query);
        drop(op);
        restarted.stop();
    }
}

#[test]
fn gamerule_changes_reach_both_clients_once_and_restore_login_flags() {
    for version in ProtocolVersion::ALL {
        let fixture = Fixture::with_layout(version, |_, _| {});
        let live = fixture.live();
        let mut op = Client::join_version(live.address, "Builder", 1, true, version);
        let mut guest = Client::join_version(live.address, "Guest", 2, true, version);
        assert_eq!(login_flags(&guest), [0, 1, 0]);
        let game = Wire::PlayGameEvent.id(version);
        let entity = Wire::PlayEntityEvent.id(version);
        for (rule, id, on, off) in [
            (
                "immediate_respawn",
                game,
                [11, 63, 128, 0, 0],
                [11, 0, 0, 0, 0],
            ),
            (
                "limited_crafting",
                game,
                [12, 63, 128, 0, 0],
                [12, 0, 0, 0, 0],
            ),
            (
                "reduced_debug_info",
                entity,
                [0, 0, 1, 0x88, 22],
                [0, 0, 1, 0x88, 23],
            ),
        ] {
            for (value, event) in [("true", on), ("false", off), ("true", on)] {
                command(
                    &mut op,
                    &format!("{rule} {value}"),
                    &["commands.gamerule.set", rule, value],
                );
                assert!(op.seen.iter().any(|p| p.id == id && p.body == event));
            }
            let repeated = match version {
                ProtocolVersion::V26_2 => "commands.gamerule.set",
                ProtocolVersion::V26_3 => "commands.gamerule.not_set",
            };
            command(&mut op, &format!("{rule} true"), &[repeated, rule, "true"]);
            assert!(!op.seen.iter().any(|p| p.id == id && p.body == on));

            // Read the guest socket through a fresh reply to catch duplicate events.
            command(&mut guest, rule, &["У вас нет прав"]);
            let events: Vec<_> = guest
                .seen
                .iter()
                .filter(|p| p.id == id && (p.body == on || p.body == off))
                .map(|p| p.body.as_slice())
                .collect();
            assert_eq!(
                events,
                [on.as_slice(), off.as_slice(), on.as_slice()],
                "{rule}"
            );
        }
        drop((guest, op));
        live.stop();

        let restarted = fixture.live();
        let guest = Client::join_version(restarted.address, "Guest", 2, true, version);
        assert_eq!(login_flags(&guest), [1, 0, 1]);
        drop(guest);
        restarted.stop();
    }
}
