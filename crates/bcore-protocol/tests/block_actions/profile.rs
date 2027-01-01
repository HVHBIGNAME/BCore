//! Reconnect and restart with different login-start UUIDs. The only fixture
//! modifications are inside the disposable world owned by this test.
use super::*;
use bcore_protocol::packet::{read_frame, read_string, write_packet, write_string};
use std::fs;
use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::time::Instant;

const BUILDER: &str = "players/data/a1b1b4de-45be-3659-b2e1-5c9a1693e63b.dat";

fn login(address: SocketAddr, v: ProtocolVersion, name: &str) -> TcpStream {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut frames = vec![];
    let mut handshake = vec![];
    encode_varint(v.protocol_id(), &mut handshake);
    write_string("localhost", &mut handshake);
    handshake.extend(address.port().to_be_bytes());
    handshake.push(2);
    write_packet(&mut frames, 0, &handshake);
    let mut start = vec![];
    write_string(name, &mut start);
    start.extend([0x55; 16]);
    write_packet(&mut frames, 0, &start);
    stream.write_all(&frames).unwrap();
    stream
}

fn refused(address: SocketAddr, v: ProtocolVersion, message: &str) {
    let mut stream = login(address, v, "Builder");
    let (id, data) = read_frame(&mut stream).unwrap();
    assert_eq!(id, 0);
    let mut bytes = &data[..];
    let text = read_string(&mut bytes, 1024).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap()["text"],
        message
    );
    assert!(bytes.is_empty());
    assert!(read_frame(&mut stream).is_err());
}

fn disconnected(server: &bcore_protocol::shared::ServerState) {
    let timeout = Instant::now() + Duration::from_secs(5);
    while server.find_by_name("Builder").is_some() && Instant::now() < timeout {
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(server.find_by_name("Builder").is_none());
}

#[test]
fn operator_ban_disconnects_rejects_login_and_allows_pardon_on_both_versions() {
    for v in ProtocolVersion::ALL {
        let fixture = Fixture::with_layout(v, |_, _| {});
        let live = fixture.live();
        let mut admin = Client::join_version(live.address, "Viewer", 2, true, v);
        let builder = Client::join_version(live.address, "Builder", 1, true, v);
        admin.command("ban buILDer repeated spam");
        disconnected(&live.state);
        admin.command("banlist");
        wait(&mut admin, Wire::PlaySystemChat, |body| {
            text_contains(body, "buILDer: repeated spam")
        });
        refused(
            live.address,
            v,
            "You are banned from this server: repeated spam",
        );
        drop(builder);
        admin.command("pardon BUILDER");
        snapshot(&mut admin, "@s");
        assert!(live.state.is_banned("Builder").is_none());
        let builder = Client::join_version(live.address, "Builder", 3, true, v);
        drop((admin, builder));
        live.stop();
    }
}

#[test]
fn profile_is_exclusive_from_login_hello_and_released_after_failed_config() {
    for v in ProtocolVersion::ALL {
        let fixture = Fixture::with_layout(v, |_, _| {});
        let live = fixture.live();
        let mut first = login(live.address, v, "Builder");
        assert_eq!(read_frame(&mut first).unwrap().0, 2);
        refused(live.address, v, "This player is already connected");
        assert_eq!(live.state.player_count(), 0);
        let mut bad = vec![];
        write_packet(&mut bad, Wire::LoginAcknowledged.id(v), &[1]);
        first.write_all(&bad).unwrap();
        assert!(read_frame(&mut first).is_err());
        assert!(!fixture.root.join(BUILDER).exists());
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        c.command("give @s bread 6");
        let inventory = snapshot(&mut c, "@s")["Inventory"].clone();
        refused(live.address, v, "This player is already connected");
        assert_eq!(snapshot(&mut c, "@s")["Inventory"], inventory);
        assert_eq!(live.state.player_count(), 1);
        drop(c);
        disconnected(&live.state);
        let mut c = Client::join_version(live.address, "Builder", 2, true, v);
        assert_eq!(snapshot(&mut c, "@s")["Inventory"], inventory);
        assert_eq!(contents(&mut c, 0, 1)[36]["count"], 6);
        drop(c);
        live.stop();
    }
}

#[test]
fn corrupt_foreign_and_incompatible_files_reject_only_the_affected_login() {
    let mut other_version = None;
    for v in ProtocolVersion::ALL {
        let fixture = Fixture::with_layout(v, |_, _| {});
        let live = fixture.live();
        let file = fixture.root.join(BUILDER);
        let mut builder = Client::join_version(live.address, "Builder", 1, true, v);
        builder.command("give @s egg 7");
        assert_eq!(snapshot(&mut builder, "@s")["Inventory"][0]["count"], 7);
        let viewer = Client::join_version(live.address, "Viewer", 2, true, v);
        live.stop();
        drop((builder, viewer));
        let saved = fs::read(&file).unwrap();
        assert!(saved.starts_with(&[31, 139, 8]));
        let other = fs::read_dir(file.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path != &file)
            .unwrap();
        let mut damaged = saved.clone();
        damaged.truncate(saved.len() / 2);
        let bad = [damaged, fs::read(other).unwrap()];
        let live = fixture.live();
        for bytes in bad.into_iter().chain(other_version.take()) {
            fs::write(&file, &bytes).unwrap();
            refused(live.address, v, "Cannot load player data");
            assert_eq!(fs::read(&file).unwrap(), bytes);
            assert_eq!(live.state.player_count(), 0);
        }
        let mut peer = Client::join_version(live.address, "Far", 1, true, v);
        assert_eq!(snapshot(&mut peer, "@s")["Inventory"], json!([]));
        fs::write(&file, &saved).unwrap();
        let mut ok = Client::join_version(live.address, "Builder", 4, true, v);
        assert_eq!(
            contents(&mut ok, 0, 1)[36],
            json!({"id":"minecraft:egg","count":7})
        );
        live.stop();
        other_version = Some(saved);
    }
}

#[test]
fn shutdown_restores_one_live_join_state_including_underground_location_and_hidden_effect() {
    for v in ProtocolVersion::ALL {
        let fixture = Fixture::with_layout(v, |_, _| {});
        let original = fixture.bytes();
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        let spawn = position(&c);
        c.command("give @s egg 13");
        c.action(6, BlockPos::new(0, 0, 0), 1);
        c.command("give @s bread 3");
        c.carried(8);
        c.command("xp set @s 8 levels");
        c.command("xp add @s 6 points");
        c.command("effect give @s hunger 2 255 true");
        wait(&mut c, Wire::PlayRemoveMobEffect, |p| p == [0x88, 3, 16]);
        c.command("effect give @s instant_damage");
        wait(&mut c, Wire::PlaySetHealth, |p| health(p).0 == 14.);
        c.mode(1);
        c.clear();
        c.command(&format!("tp @s 6.5 55.25 {} 87 -23", z(v)));
        wait(&mut c, Wire::PlayPlayerPosition, |_| true);
        wait(&mut c, Wire::PlayLevelChunkWithLight, |_| true);
        c.command("effect give @s resistance infinite");
        c.command("effect give @s resistance 4 255 true");
        let before = snapshot(&mut c, "@s");
        assert_eq!(before["Pos"], json!([6.5, 55.25, z(v)]));
        assert_eq!(before["Rotation"], json!([87., -23.]));
        assert_eq!(before["Health"], 14.);
        assert!(before["foodLevel"].as_i64().unwrap() < 18);
        assert_eq!(before["XpLevel"], 8);
        assert_eq!(before["XpTotal"], 6);
        assert_eq!(before["SelectedItemSlot"], 8);
        live.stop();
        drop(c);
        assert!(fixture.root.join(BUILDER).is_file());
        let restart = fixture.live();
        let mut restored = Client::join_version(restart.address, "Builder", 9, false, v);
        let at = position(&restored);
        assert_eq!([at.x, at.y, at.z], [6.5, 55.25, z(v)]);
        assert_eq!([at.yaw, at.pitch], [87., -23.]);
        for wire in [
            Wire::PlayLogin,
            Wire::PlayPlayerPosition,
            Wire::PlayPlayerAbilities,
            Wire::PlaySetHealth,
            Wire::PlaySetExperience,
            Wire::PlaySetHeldSlot,
            Wire::PlayContainerSetContent,
            Wire::PlayUpdateMobEffect,
        ] {
            assert_eq!(frames(&restored.seen, wire.id(v)).count(), 1, "{wire:?}");
        }
        let bytes = |wire: Wire| frames(&restored.seen, wire.id(v)).next().unwrap();
        let play = bytes(Wire::PlayLogin);
        let previous = if v == ProtocolVersion::V26_2 { 255 } else { 0 };
        assert!(
            play.ends_with(&[1, previous, 0, 0, 0, 0, 63, 0, 0]),
            "creative mode and overworld flags"
        );
        assert_eq!(bytes(Wire::PlayPlayerAbilities)[0], 0x0d);
        assert_eq!(bytes(Wire::PlaySetHeldSlot), [8]);
        assert_eq!(
            health(bytes(Wire::PlaySetHealth)),
            (14., before["foodLevel"].as_u64().unwrap() as u8, 0.)
        );
        assert_eq!(
            bytes(Wire::PlaySetExperience),
            [&(6f32 / 23.).to_be_bytes()[..], &[8, 6]].concat()
        );
        let effect = bytes(Wire::PlayUpdateMobEffect);
        assert!(effect.starts_with(&[0x88, 3, 10, 0xff, 1]));
        assert_eq!(effect.last(), Some(&8));
        let inv = contents(&mut restored, 0, 1);
        assert_eq!(inv[36], json!({"id":"minecraft:bread","count":3}));
        assert_eq!(inv[45], json!({"id":"minecraft:egg","count":13}));
        assert_eq!(snapshot(&mut restored, "@s"), before);
        restored.send(SB_PLAYER_LOADED, &[]);
        wait(&mut restored, Wire::PlayUpdateMobEffect, |p| {
            p == [0x88, 3, 10, 0, 255, 255, 255, 255, 15, 6]
        });
        restored.clear();
        restored.command("spawn");
        wait(&mut restored, Wire::PlayPlayerPosition, |_| true);
        let returned = position(&restored);
        assert_eq!(
            [returned.x, returned.y, returned.z],
            [spawn.x, spawn.y, spawn.z]
        );
        restart.stop();
        assert!(original == fixture.bytes());
    }
}

#[test]
fn open_chest_disconnect_and_shutdown_preserve_enchanted_cursor_exactly_once() {
    for v in ProtocolVersion::ALL {
        for full in [false, true] {
            let (fixture, pos) = layout(v, TABLE, SEED, block_state::AIR);
            let live = fixture.live();
            let mut c = Client::join_version(live.address, "Builder", 1, true, v);
            at_chest(&mut c, pos);
            if full {
                c.command("give @s stone 2304");
                assert_eq!(
                    snapshot(&mut c, "@s")["Inventory"]
                        .as_array()
                        .unwrap()
                        .len(),
                    36
                );
            }
            let leggings = open(&mut c, pos, 1, 1)[3].clone();
            assert_eq!(leggings, native()[3]);
            click(&mut c, 1, 1, 3, 0, 0);
            let after = contents(&mut c, 1, 2);
            assert!(after[3].is_null());
            assert_eq!(after[63], leggings);
            if !full {
                drop(c);
                disconnected(&live.state);
                let mut c = Client::join_version(live.address, "Builder", 3, true, v);
                let reconnected = contents(&mut c, 0, 1);
                assert_eq!(reconnected[36], leggings);
                assert!(reconnected[46].is_null());
                assert!(open(&mut c, pos, 1, 1)[3].is_null());
            }
            live.stop();
            assert!(saved(&fixture, pos).slots()[3].is_none());
            let world = fixture.bytes();
            let live = fixture.live();
            let mut c = Client::join_version(live.address, "Builder", 8, true, v);
            assert_eq!(frames(&c.seen, Wire::PlayOpenScreen.id(v)).count(), 0);
            let items = contents(&mut c, 0, 1);
            assert_eq!(items.iter().filter(|s| **s == leggings).count(), 1);
            if full {
                assert_eq!(items[46], leggings);
                assert!(items[9..45]
                    .iter()
                    .all(|s| s["id"] == "minecraft:stone" && s["count"] == 64));
                click(&mut c, 0, 1, 36, 0, 0);
                let changed = contents(&mut c, 0, 2);
                assert_eq!(changed[36], leggings);
                assert_eq!(changed[46]["count"], 64);
            } else {
                assert_eq!(items[36], leggings);
                assert!(items[46].is_null());
            }
            live.stop();
            assert!(world == fixture.bytes());
        }
    }
}

#[test]
fn game_rules_recheck_keep_inventory_after_restart_before_respawn() {
    for v in ProtocolVersion::ALL {
        let fixture = Fixture::with_layout(v, |_, _| {});
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        c.command("gamerule keep_inventory true");
        c.command("gamerule show_death_messages false");
        c.command("give @s bread 4");
        c.command("xp set @s 5 levels");
        c.command("kill");
        let empty = [0x88, 3, 8, 0, 0];
        wait(&mut c, Wire::PlayPlayerCombatKill, |p| p == empty);
        let dead = snapshot(&mut c, "@s");
        assert_eq!(dead["Inventory"][0]["count"], 4);
        assert_eq!(dead["Health"], 0.);
        live.stop();

        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 2, true, v);
        wait(&mut c, Wire::PlayPlayerCombatKill, |p| p == empty);
        let restored = snapshot(&mut c, "@s");
        assert_eq!(restored["Inventory"], dead["Inventory"]);
        assert_eq!(restored["XpLevel"], 5);
        c.command("gamerule keep_inventory false");
        c.clear();
        c.send(SB_CLIENT_COMMAND, &[0]);
        wait(&mut c, Wire::PlaySetHealth, |p| health(p) == (20., 20, 5.));
        c.send(SB_PLAYER_LOADED, &[]);
        let alive = snapshot(&mut c, "@s");
        assert_eq!(alive["Inventory"], json!([]));
        assert_eq!(alive["XpLevel"], 0);
        assert_eq!(frames(&c.seen, Wire::PlayAddEntity.id(v)).count(), 0);
        live.stop();
    }
}

#[test]
fn reconnect_after_death_shows_respawn_without_duplicate_death_or_items() {
    for v in ProtocolVersion::ALL {
        let fixture = Fixture::with_layout(v, |_, _| {});
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        let spawn = position(&c);
        c.move_to(6., 65., z(v));
        c.command("give @s bread 4");
        c.command("xp set @s 5 levels");
        c.command("kill");
        wait(&mut c, Wire::PlayPlayerCombatKill, |_| true);
        wait(&mut c, Wire::PlayAddEntity, |_| true);
        let original = drops::only_spawn(&c);
        assert_eq!(snapshot(&mut c, "@s")["Health"], 0.);
        live.stop();
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 2, true, v);
        assert_eq!(frames(&c.seen, Wire::PlayPlayerCombatKill.id(v)).count(), 1);
        // Pairing is allowed as soon as the connection has received the column,
        // including before the final chunk batch. The old entity is still there.
        wait(&mut c, Wire::PlayAddEntity, |_| true);
        let restored = drops::only_spawn(&c);
        assert_ne!(original.id, restored.id);
        assert_eq!(original.uuid, restored.uuid);
        drops::expect_bread(&mut c, restored.id, 4);
        let dead = snapshot(&mut c, "@s");
        assert_eq!(dead["Pos"], json!([6., 65., z(v)]));
        assert_eq!(dead["Health"], 0.);
        assert_eq!(dead["Inventory"], json!([]));
        assert_eq!(dead["XpLevel"], 5);
        assert_eq!(frames(&c.seen, Wire::PlayAddEntity.id(v)).count(), 1);
        assert_eq!(frames(&c.seen, Wire::PlayTakeItemEntity.id(v)).count(), 0);
        c.clear();
        c.send(SB_CLIENT_COMMAND, &[0]);
        wait(&mut c, Wire::PlaySetHealth, |p| health(p) == (20., 20, 5.));
        let at = position(&c);
        assert_eq!([at.x, at.y, at.z], [spawn.x, spawn.y, spawn.z]);
        c.send(SB_PLAYER_LOADED, &[]);
        assert_eq!(snapshot(&mut c, "@s")["XpLevel"], 0);
        live.stop();
    }
}
