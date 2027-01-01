//! Observe live 776/777 sockets, including the server's own read-only command
//! response. No inbound or outbound translation is performed on responses here.
use std::time::Duration;

use bcore_core::{varint::encode_varint, BlockPos};
use bcore_protocol::blocks::packets::{SB_CLIENT_COMMAND, SB_SET_CREATIVE_SLOT, SB_USE_ITEM};
use bcore_protocol::chunk::block_state::{STONE, WATER};
use bcore_protocol::gameplay::Difficulty;
use bcore_protocol::protocol::{Packet as Wire, ProtocolVersion};
use bcore_protocol::protocol_26_3::{
    decode_player_position, encode_accept_teleportation_payload, PlayerPosition,
};
use bcore_protocol::world::{SB_MOVE_STATUS, SB_PLAYER_LOADED, SB_TELEPORT_CONFIRM};
use serde_json::{json, Value};

use super::client::{packed, Client, Packet};
use super::server::Fixture;

#[path = "chest.rs"]
mod chest;
#[path = "environment.rs"]
mod environment;

fn frames(packets: &[Packet], id: i32) -> impl DoubleEndedIterator<Item = &[u8]> {
    packets
        .iter()
        .filter(move |p| p.id == id)
        .map(|p| p.body.as_slice())
}

fn wait(client: &mut Client, wire: Wire, test: impl Fn(&[u8]) -> bool) {
    let id = wire.id(client.version);
    assert!(
        client.wait(|ps| frames(ps, id).any(&test)),
        "missing {wire:?} on {:?}, ids: {:?}",
        client.version,
        client.seen.iter().map(|p| p.id).collect::<Vec<_>>()
    );
}

fn has(client: &Client, wire: Wire, body: &[u8]) -> bool {
    frames(&client.seen, wire.id(client.version)).any(|s| s == body)
}

fn text_contains(body: &[u8], text: &str) -> bool {
    body.windows(text.len()).any(|w| w == text.as_bytes())
}

#[test]
fn private_messages_reach_only_sender_and_target_on_both_versions() {
    for v in ProtocolVersion::ALL {
        let fixture = Fixture::with_layout(v, |_, _| {});
        let live = fixture.live();
        let mut a = Client::join_version(live.address, "Builder", 1, true, v);
        let mut b = Client::join_version(live.address, "Viewer", 2, true, v);
        let mut other = Client::join_version(live.address, "Far", 3, true, v);
        live.state.remove_op("Builder");
        for alias in ["msg", "tell", "w"] {
            let message = format!("закрытый текст {alias}");
            a.command(&format!("{alias} viewer {message}"));
            wait(&mut a, Wire::PlaySystemChat, |body| {
                text_contains(body, &format!("Вы → Viewer: {message}"))
            });
            wait(&mut b, Wire::PlaySystemChat, |body| {
                text_contains(body, &format!("Builder → Вы: {message}"))
            });
        }
        snapshot(&mut other, "@s");
        assert!(!other
            .seen
            .iter()
            .any(|p| text_contains(&p.body, "закрытый текст")));
        drop((a, b, other));
        live.stop();
    }
}

/// A read of the target queued after previous requests is also a tick barrier.
fn snapshot(client: &mut Client, target: &str) -> Value {
    let start = client.seen.len();
    client.command(&format!("data get entity {target}"));
    let id = Wire::PlaySystemChat.id(client.version);
    let json = |ps: &[Packet]| {
        frames(&ps[start..], id).find_map(|body| {
            let begin = body.iter().position(|&b| b == b'{')?;
            let end = body.iter().rposition(|&b| b == b'}')?;
            if begin > end {
                return None;
            }
            serde_json::from_slice::<Value>(&body[begin..=end]).ok()
        })
    };
    assert!(
        client.wait(|ps| json(ps).is_some()),
        "missing data for {target}"
    );
    json(&client.seen).unwrap()
}

fn position(c: &Client) -> PlayerPosition {
    decode_player_position(
        frames(&c.seen, Wire::PlayPlayerPosition.id(c.version))
            .next_back()
            .unwrap(),
    )
    .unwrap()
}

fn confirm(c: &mut Client, p: &PlayerPosition) {
    let mut reply = Vec::new();
    match c.version {
        ProtocolVersion::V26_2 => encode_varint(p.teleport_id, &mut reply),
        ProtocolVersion::V26_3 => {
            reply = encode_accept_teleportation_payload(&p.accept_teleportation())
        }
    }
    c.send(SB_TELEPORT_CONFIRM, &reply);
}

fn z(version: ProtocolVersion) -> f64 {
    if version == ProtocolVersion::V26_2 {
        -5.5
    } else {
        4.5
    }
}

fn rise(client: &mut Client, x: f64, y: f64) {
    client.mode(1);
    client.move_to(x, y, z(client.version));
    client.mode(0);
    client.clear();
}

fn health(body: &[u8]) -> (f32, u8, f32) {
    assert_eq!(body.len(), 9);
    (
        f32::from_be_bytes(body[..4].try_into().unwrap()),
        body[4],
        f32::from_be_bytes(body[5..].try_into().unwrap()),
    )
}

#[test]
fn ground_claims_do_not_prevent_fall_damage_or_server_gravity() {
    for v in ProtocolVersion::ALL {
        let fixture = Fixture::with_layout(v, |_, _| {});
        let live = fixture.live();
        let mut client = Client::join_version(live.address, "Builder", 1, true, v);
        let start = position(&client);
        rise(&mut client, start.x, 73.);
        client.move_to(start.x, 70., z(v));
        client.send(SB_MOVE_STATUS, &[1]);
        client.move_to(start.x, 65., z(v));
        wait(&mut client, Wire::PlaySetHealth, |p| {
            health(p) == (15., 20, 5.)
        });
        assert!(has(&client, Wire::PlayDamageEvent, &[0x88, 3, 10, 0, 0, 0]));
        assert!(has(
            &client,
            Wire::PlayHurtAnimation,
            &[0x88, 3, 0, 0, 0, 0]
        ));
        assert_eq!(snapshot(&mut client, "@s")["OnGround"], true);
        wait(&mut client, Wire::PlaySetHealth, |p| health(p).0 > 15.);
        rise(&mut client, start.x, 71.);
        for _ in 0..5 {
            client.send(SB_MOVE_STATUS, &[1]);
        }
        wait(&mut client, Wire::PlayPlayerPosition, |p| {
            decode_player_position(p).unwrap().y == 65.
        });
        let corrections: Vec<_> = frames(&client.seen, Wire::PlayPlayerPosition.id(v))
            .map(|p| decode_player_position(p).unwrap())
            .collect();
        assert!(corrections.len() >= 2);
        assert!(corrections[0].delta_y < 0.);
        assert!(corrections
            .windows(2)
            .all(|p| p[1].teleport_id > p[0].teleport_id && p[1].y < p[0].y));
        assert!(has(&client, Wire::PlayDamageEvent, &[0x88, 3, 10, 0, 0, 0]));
        assert!(frames(&client.seen, Wire::PlayForgetLevelChunk.id(v))
            .next()
            .is_none());
        assert_eq!(
            snapshot(&mut client, "@s")["Pos"],
            json!([start.x, 65., z(v)])
        );
        drop(client);
        live.stop();
    }
}

#[test]
fn falling_into_water_and_slow_falling_cancel_damage() {
    for v in ProtocolVersion::ALL {
        let z = z(v);
        let fixture = Fixture::with_layout(v, |chunk, column| {
            if chunk == (0, if z < 0. { -1 } else { 0 }) {
                column.set(5, 65, (z.floor() as i32).rem_euclid(16) as usize, WATER);
            }
        });
        let live = fixture.live();
        let mut client = Client::join_version(live.address, "Builder", 1, true, v);
        client.move_to(5.5, 65., z);
        rise(&mut client, 5.5, 73.);
        client.move_to(5.5, 65., z);
        let wet = snapshot(&mut client, "@s");
        assert_eq!(wet["Pos"], json!([5.5, 65., z]));
        assert_eq!(wet["Health"], 20.);
        assert!(frames(&client.seen, Wire::PlayDamageEvent.id(v))
            .next()
            .is_none());
        client.command("effect give @s minecraft:slow_falling infinite 0 true");
        wait(&mut client, Wire::PlayUpdateMobEffect, |p| {
            p == [0x88, 3, 27, 0, 255, 255, 255, 255, 15, 8]
        });
        rise(&mut client, 8.5, 73.);
        client.move_to(8.5, 65., z);
        client.command("effect clear @s slow_falling");
        wait(&mut client, Wire::PlayRemoveMobEffect, |p| {
            p == [0x88, 3, 27]
        });
        assert_eq!(snapshot(&mut client, "@s")["Health"], 20.);
        assert!(frames(&client.seen, Wire::PlayDamageEvent.id(v))
            .next()
            .is_none());
        drop(client);
        live.stop();
    }
}

#[test]
fn walls_and_pending_teleports_block_movement_and_edits_without_retiring_local_terrain() {
    for v in ProtocolVersion::ALL {
        let z = z(v);
        let fixture = Fixture::with_layout(v, |chunk, column| {
            if chunk == (0, if z < 0. { -1 } else { 0 }) {
                for y in 65..68 {
                    column.set(7, y, (z.floor() as i32).rem_euclid(16) as usize, STONE);
                }
            }
        });
        let before = fixture.bytes();
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        c.mode(3);
        c.move_to(5.5, 65., z);
        c.mode(1);
        c.clear();
        c.confirm_teleports = false;
        c.move_to(9., 65., z);
        wait(&mut c, Wire::PlayPlayerPosition, |_| true);
        let correction = position(&c);
        assert!((correction.x - 6.7).abs() < 1.0e-6);
        let wall = BlockPos::new(7, 65, z.floor() as i32);
        let mut invalid = correction.clone();
        invalid.teleport_id -= 1;
        confirm(&mut c, &invalid);
        c.move_to(8., 65., z);
        c.action(0, wall, 1);
        c.ack(1);
        assert_eq!(fixture.bytes(), before);
        assert_eq!(snapshot(&mut c, "@s")["Pos"][0], correction.x);
        assert!(frames(&c.seen, Wire::PlayForgetLevelChunk.id(v))
            .next()
            .is_none());
        confirm(&mut c, &correction);
        c.move_to(6., 65., z);
        assert_eq!(snapshot(&mut c, "@s")["Pos"][0], 6.);
        c.clear();
        c.command(&format!("tp 4.5 65 {z}"));
        c.move_to(7.5, 65., z);
        wait(&mut c, Wire::PlayPlayerPosition, |_| true);
        let teleport = position(&c);
        assert_eq!(teleport.x, 4.5);
        confirm(&mut c, &correction);
        c.action(0, wall, 2);
        c.ack(2);
        assert_eq!(fixture.bytes(), before);
        assert!(frames(&c.seen, Wire::PlayLevelChunkWithLight.id(v))
            .next()
            .is_none());
        confirm(&mut c, &teleport);
        wait(&mut c, Wire::PlayLevelChunkWithLight, |_| true);
        c.action(0, wall, 3);
        c.ack(3);
        assert_eq!(fixture.read(wall), 0);
        drop(c);
        live.stop();
    }
}

#[test]
fn protocol_777_checks_echo_coordinates_as_movement_and_rejects_non_finite_values() {
    let v = ProtocolVersion::V26_3;
    let fixture = Fixture::with_layout(v, |_, _| {});
    let before = fixture.bytes();
    let live = fixture.live();
    let mut c = Client::join_version(live.address, "Builder", 1, true, v);
    let start = position(&c);
    c.clear();
    c.confirm_teleports = false;
    c.move_to(start.x + 30., 65., start.z);
    wait(&mut c, Wire::PlayPlayerPosition, |_| true);
    let mut invalid = position(&c);
    assert_eq!(invalid.x, start.x);
    invalid.x += 20.;
    c.clear();
    confirm(&mut c, &invalid);
    wait(&mut c, Wire::PlayPlayerPosition, |_| true);
    let mut correction = position(&c);
    assert!(correction.teleport_id > invalid.teleport_id);
    assert_eq!(correction.x, start.x);
    correction.x += 0.125;
    correction.yaw = 45.;
    confirm(&mut c, &correction);
    let received = snapshot(&mut c, "@s");
    assert_eq!(received["Pos"][0], correction.x);
    assert_eq!(received["Rotation"][0], 45.);
    assert!(frames(&c.seen, Wire::PlayForgetLevelChunk.id(v))
        .next()
        .is_none());
    correction.x = f64::NAN;
    confirm(&mut c, &correction);
    c.expect_closed();
    live.stop();
    assert_eq!(before, fixture.bytes());
}

#[test]
fn death_is_once_per_life_and_reentry_requires_confirmation_and_loading() {
    for v in ProtocolVersion::ALL {
        let fixture = Fixture::with_layout(v, |_, _| {});
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        let start = position(&c);
        let mut peer = Client::join_version(live.address, "Guest", 2, true, v);
        c.clear();
        peer.clear();
        c.command("give @s bread 3");
        c.command("xp add @s 7");
        c.command("effect give @s resistance infinite 4");
        c.command("kill");
        c.command("kill");
        wait(&mut c, Wire::PlayPlayerCombatKill, |p| {
            text_contains(p, "Builder was killed")
        });
        assert!(has(&c, Wire::PlaySetExperience, &[0, 0, 0, 0, 1, 7]));
        assert!(has(&c, Wire::PlayDamageEvent, &[0x88, 3, 19, 0, 0, 0]));
        assert!(has(&c, Wire::PlayEntityEvent, &[0, 0, 1, 0x88, 3]));
        assert_eq!(
            frames(&c.seen, Wire::PlaySetHealth.id(v))
                .map(health)
                .collect::<Vec<_>>(),
            [(0., 20, 5.)]
        );
        wait(&mut peer, Wire::PlayAddEntity, |_| true);
        assert!(frames(&peer.seen, Wire::PlaySystemChat.id(v))
            .any(|p| text_contains(p, "Builder was killed")));
        assert!(frames(&peer.seen, Wire::PlaySetHealth.id(v))
            .next()
            .is_none());
        assert_eq!(snapshot(&mut c, "@s")["Inventory"], json!([]));
        assert_eq!(frames(&c.seen, Wire::PlayPlayerCombatKill.id(v)).count(), 1);
        assert_eq!(frames(&c.seen, Wire::PlayAddEntity.id(v)).count(), 1);
        c.clear();
        c.confirm_teleports = false;
        c.send(SB_CLIENT_COMMAND, &[0]);
        c.send(SB_CLIENT_COMMAND, &[0]);
        wait(&mut c, Wire::PlaySetHealth, |p| health(p) == (20., 20, 5.));
        let spawn = position(&c);
        assert_eq!([spawn.x, spawn.y, spawn.z], [start.x, start.y, start.z]);
        assert!(spawn.teleport_id > start.teleport_id);
        let data = frames(&c.seen, Wire::PlayRespawn.id(v)).next().unwrap();
        let death = packed(BlockPos::new(
            start.x.floor() as i32,
            65,
            start.z.floor() as i32,
        ));
        assert!(data.ends_with(&[death.as_slice(), &[0, 63, 0]].concat()));
        assert!(has(&c, Wire::PlayGameEvent, &[13, 0, 0, 0, 0]));
        assert!(has(&c, Wire::PlaySetExperience, &[0; 6]));
        assert!(has(&c, Wire::PlayChangeDifficulty, &[1, 0]));
        c.command("xp add @s 1 levels");
        confirm(&mut c, &spawn);
        wait(&mut c, Wire::PlayLevelChunkWithLight, |_| true);
        c.command("xp add @s 2 levels");
        c.send(SB_PLAYER_LOADED, &[]);
        c.command("xp add @s 4 levels");
        wait(&mut c, Wire::PlaySetExperience, |p| p == [0, 0, 0, 0, 4, 0]);
        assert_eq!(frames(&c.seen, Wire::PlayRespawn.id(v)).count(), 1);
        assert_eq!(frames(&c.seen, Wire::PlaySetExperience.id(v)).count(), 2);
        assert_eq!(snapshot(&mut c, "Guest")["XpLevel"], 0);
        drop((peer, c));
        live.stop();
    }
}

#[test]
fn eating_must_complete_in_the_same_hand_and_never_consumes_the_cursor() {
    for v in ProtocolVersion::ALL {
        let fixture = Fixture::with_layout(v, |_, _| {});
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        c.command("give @s bread 2");
        c.command("effect give @s hunger 1 255 true");
        wait(&mut c, Wire::PlayRemoveMobEffect, |p| p == [0x88, 3, 16]);
        let hungry = snapshot(&mut c, "@s");
        assert_eq!(hungry["foodLevel"], 19);
        assert_eq!(hungry["Inventory"][0]["count"], 2);
        let use_item = |hand: u8, seq: u8| [hand, seq, 0, 0, 0, 0, 0, 0, 0, 0];
        c.clear();
        c.send(SB_USE_ITEM, &use_item(0, 1));
        c.action(5, BlockPos::new(0, 0, 0), 0);
        c.ack(1);
        assert!(has(&c, Wire::PlaySetEntityData, &[0x88, 3, 8, 0, 1, 255]));
        assert!(has(&c, Wire::PlaySetEntityData, &[0x88, 3, 8, 0, 0, 255]));
        assert!(!has(&c, Wire::PlayEntityEvent, &[0, 0, 1, 0x88, 9]));
        c.action(6, BlockPos::new(0, 0, 0), 0);
        c.send(SB_USE_ITEM, &use_item(1, 2));
        c.ack(2);
        wait(&mut c, Wire::PlaySetHealth, |p| health(p) == (20., 20, 6.));
        assert!(has(&c, Wire::PlaySetEntityData, &[0x88, 3, 8, 0, 3, 255]));
        assert!(has(&c, Wire::PlayEntityEvent, &[0, 0, 1, 0x88, 9]));
        let after = snapshot(&mut c, "@s");
        assert_eq!(
            after["Inventory"],
            json!([{"Slot":-106,"id":"minecraft:bread","count":1}])
        );
        c.send(SB_USE_ITEM, &use_item(1, 3));
        c.ack(3);
        assert_eq!(snapshot(&mut c, "@s")["Inventory"], after["Inventory"]);
        drop(c);
        live.stop();
    }
}

#[test]
fn player_commands_are_ordered_private_and_scoped_to_their_own_server() {
    let va = ProtocolVersion::V26_3;
    let vb = ProtocolVersion::V26_2;
    let first = Fixture::with_layout(va, |_, _| {});
    let second = Fixture::new();
    let a = first.live();
    let b = second.live();
    let mut admin = Client::join_version(a.address, "Builder", 1, true, va);
    let mut guest = Client::join_version(a.address, "Guest", 2, true, va);
    let mut other = Client::join_version(b.address, "Builder", 1, true, vb);
    guest.clear();
    for cmd in [
        "xp add @s 1 levels",
        "effect give @s instant_damage",
        "difficulty hard",
        "tp 4 70 5",
        "gamemode creative",
        "kill Builder",
        "give @s bread",
        "data get entity Builder",
    ] {
        guest.command(cmd);
    }
    guest.send(SB_SET_CREATIVE_SLOT, &[0, 36, 1, 1, 0, 0]);
    wait(&mut guest, Wire::PlaySetPlayerInventory, |p| p == [0, 0]);
    assert_eq!(
        frames(&guest.seen, Wire::PlaySystemChat.id(va))
            .filter(|p| text_contains(p, "нет прав"))
            .count(),
        8
    );
    assert_eq!(a.state.difficulty(), Difficulty::Easy);
    assert_eq!(snapshot(&mut admin, "Guest")["Inventory"], json!([]));
    admin.command("difficulty normal");
    admin.command("experience set guest 8 levels");
    admin.command("xp add Guest 5 points");
    admin.command("give Guest bread 3");
    admin.command("clear Guest bread 1");
    let state = snapshot(&mut admin, "Guest");
    assert_eq!(state["XpLevel"], 8);
    assert_eq!(state["XpTotal"], 5);
    assert_eq!(state["Inventory"][0]["count"], 2);
    assert_eq!(state["playerGameType"], 0);
    wait(&mut guest, Wire::PlayChangeDifficulty, |p| p == [2, 0]);
    wait(&mut guest, Wire::PlaySetExperience, |p| p[4..] == [8, 5]);
    assert!(!guest.collect(Duration::from_millis(100), |ps| frames(
        ps,
        Wire::PlaySystemChat.id(va)
    )
    .any(|p| text_contains(p, "удалено предметов"))));
    assert_eq!(snapshot(&mut admin, "@s")["Inventory"], json!([]));
    assert_eq!(a.state.difficulty(), Difficulty::Normal);
    assert_eq!(b.state.difficulty(), Difficulty::Easy);
    assert_eq!(snapshot(&mut other, "@s")["XpLevel"], 0);
    let new = Client::join_version(a.address, "Late", 3, true, va);
    assert!(has(&new, Wire::PlayChangeDifficulty, &[2, 0]));
    drop((admin, guest, other, new));
    a.stop();
    b.stop();
}
