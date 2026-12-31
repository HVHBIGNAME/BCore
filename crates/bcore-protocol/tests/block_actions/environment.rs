//! Wire checks on isolated flat columns; IDs here are in the player's actual version.
use super::*;
use bcore_protocol::blocks::packets::{SB_PLAYER_COMMAND, SB_PLAYER_INPUT};
use bcore_protocol::packet::read_varint;
use bcore_worldgen::block_predicate::catalog;

fn hazard_world(version: ProtocolVersion, layout: &[(usize, i32, u32)]) -> Fixture {
    let bz = z(version).floor() as i32;
    Fixture::with_layout(version, |chunk, column| {
        if chunk == (0, bz.div_euclid(16)) {
            for &(x, y, state) in layout {
                assert!(column.set(x, y, bz.rem_euclid(16) as usize, state));
            }
        }
    })
}

fn state(name: &str) -> u32 {
    catalog().default_state(name).unwrap()
}

fn air(body: &[u8]) -> Option<i32> {
    let mut source = body.strip_prefix(&[0x88, 3, 1, 1])?;
    let ticks = read_varint(&mut source).unwrap();
    assert_eq!(source, [255]);
    Some(ticks)
}

fn damage(kind: u8) -> [u8; 6] {
    [0x88, 3, kind, 0, 0, 0]
}

fn at(c: &mut Client, x: f64) {
    c.move_to(x, 65., z(c.version));
}

#[test]
fn crossing_both_liquids_ends_dry_and_uses_the_actual_direction_of_travel() {
    for v in ProtocolVersion::ALL {
        let fixture = hazard_world(v, &[(5, 65, WATER), (7, 65, state("lava"))]);
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        c.mode(3);
        at(&mut c, 3.5);
        c.mode(0);
        c.command("effect give @s fire_resistance infinite 0 true");
        at(&mut c, 8.5);
        wait(&mut c, Wire::PlaySetEntityData, |p| {
            p == [0x88, 3, 0, 0, 1, 255]
        });
        let hot = snapshot(&mut c, "@s");
        assert!(hot["Fire"].as_i64().unwrap() > 0);
        assert_eq!(hot["Pos"], json!([8.5, 65., z(v)]));
        c.clear();
        at(&mut c, 3.5);
        wait(&mut c, Wire::PlaySetEntityData, |p| {
            p == [0x88, 3, 0, 0, 0, 255]
        });
        let cool = snapshot(&mut c, "@s");
        assert_eq!(cool["Pos"], json!([3.5, 65., z(v)]));
        assert_eq!(cool["Fire"], -20);
        assert_eq!(cool["Air"], 300);
        assert_eq!(cool["Health"], 20.);
        drop(c);
        live.stop();
    }
}

#[test]
fn diagonal_contact_keeps_axis_order_after_the_longer_axis_is_clipped() {
    for v in ProtocolVersion::ALL {
        let bz = z(v).floor() as i32;
        let fixture = Fixture::with_layout(v, |chunk, column| {
            if chunk == (0, bz.div_euclid(16)) {
                let local = bz.rem_euclid(16) as usize;
                assert!(column.set(5, 65, local, STONE));
                assert!(column.set(3, 65, local + 1, state("lava")));
            }
        });
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        c.mode(3);
        at(&mut c, 3.5);
        c.mode(0);
        c.clear();
        c.move_to(8.5, 65., z(v) + 3.);
        wait(&mut c, Wire::PlayPlayerPosition, |body| {
            let actual = decode_player_position(body).unwrap();
            (actual.x - 4.7).abs() < 1e-6 && actual.z == z(v) + 3.
        });
        let result = snapshot(&mut c, "@s");
        assert_eq!(result["Health"], 20.);
        assert_eq!(result["Fire"], -20);
        assert!(frames(&c.seen, Wire::PlayDamageEvent.id(v))
            .next()
            .is_none());
        drop(c);
        live.stop();
    }
}

#[test]
fn lethal_lava_with_submerged_eyes_resets_air_and_health_on_respawn() {
    for v in ProtocolVersion::ALL {
        let fixture = hazard_world(v, &[(5, 65, state("lava")), (5, 66, WATER)]);
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        let start = position(&c);
        c.clear();
        at(&mut c, 5.5);
        wait(&mut c, Wire::PlayPlayerCombatKill, |p| {
            text_contains(p, "Builder tried to swim in lava")
        });
        let dead = snapshot(&mut c, "@s");
        assert_eq!(dead["Health"], 0.);
        assert!((1..300).contains(&dead["Air"].as_i64().unwrap()));
        assert!(dead["Fire"].as_i64().unwrap() <= 0);
        assert_eq!(frames(&c.seen, Wire::PlayPlayerCombatKill.id(v)).count(), 1);
        c.clear();
        c.send(SB_CLIENT_COMMAND, &[0]);
        wait(&mut c, Wire::PlaySetHealth, |body| {
            health(body) == (20., 20, 5.)
        });
        let frames_for = |wire: Wire| c.seen.iter().position(|p| p.id == wire.id(v)).unwrap();
        assert!(frames_for(Wire::PlayRespawn) < frames_for(Wire::PlaySetEntityData));
        assert!(frames_for(Wire::PlaySetEntityData) < frames_for(Wire::PlayPlayerPosition));
        assert_eq!(
            frames(&c.seen, Wire::PlaySetEntityData.id(v))
                .filter_map(air)
                .collect::<Vec<_>>(),
            [300]
        );
        wait(&mut c, Wire::PlayLevelChunkWithLight, |_| true);
        c.send(SB_PLAYER_LOADED, &[]);
        let restored = snapshot(&mut c, "@s");
        assert_eq!(restored["Air"], 300);
        assert_eq!(restored["Health"], 20.);
        assert_eq!(restored["Fire"], -20);
        assert_eq!(restored["Pos"], json!([start.x, start.y, start.z]));
        drop(c);
        live.stop();
    }
}

#[test]
fn eye_submersion_sends_all_air_values_then_drowning_and_refill_on_both_wires() {
    for v in ProtocolVersion::ALL {
        let fixture = hazard_world(
            v,
            &[
                (5, 65, WATER),
                (5, 66, WATER),
                (6, 65, WATER),
                (6, 66, state("bubble_column")),
            ],
        );
        let before = fixture.bytes();
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        c.clear();
        at(&mut c, 5.5);
        let metadata = Wire::PlaySetEntityData.id(v);
        let event = Wire::PlayDamageEvent.id(v);
        assert!(
            c.collect(Duration::from_secs(23), |packets| frames(packets, event)
                .any(|body| body == damage(6)))
        );
        wait(&mut c, Wire::PlaySetHealth, |body| health(body).0 == 18.);
        assert!(has(&c, Wire::PlayEntityEvent, &[0, 0, 1, 0x88, 67]));
        let stream: Vec<_> = frames(&c.seen, metadata).filter_map(air).collect();
        assert_eq!(stream, (-19..300).rev().chain([0]).collect::<Vec<_>>());
        c.clear();
        at(&mut c, 6.5);
        wait(&mut c, Wire::PlaySetEntityData, |body| {
            air(body) == Some(300)
        });
        let recovered: Vec<_> = frames(&c.seen, metadata).filter_map(air).collect();
        let increasing = &recovered[recovered.iter().position(|&n| n > 0).unwrap()..];
        assert!(increasing.windows(2).all(|w| w[1] == (w[0] + 4).min(300)));
        assert_eq!(snapshot(&mut c, "@s")["Air"], 300);
        assert!(frames(&c.seen, event).next().is_none());
        drop(c);
        live.stop();
        assert_eq!(fixture.bytes(), before);
    }
}

#[test]
fn lava_resistance_fire_flags_and_water_extinguishing_do_not_replace_other_player_flags() {
    for v in ProtocolVersion::ALL {
        let fixture = hazard_world(v, &[(5, 65, state("lava")), (7, 65, WATER)]);
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        c.command("effect give @s fire_resistance infinite 0 true");
        c.send(SB_PLAYER_COMMAND, &[0x88, 3, 1, 0]);
        at(&mut c, 5.5);
        wait(&mut c, Wire::PlaySetEntityData, |p| {
            p == [0x88, 3, 0, 0, 9, 255]
        });
        let protected = snapshot(&mut c, "@s");
        assert_eq!(protected["Fire"], 300);
        assert_eq!(protected["Health"], 20.);
        assert!(frames(&c.seen, Wire::PlayDamageEvent.id(v))
            .next()
            .is_none());
        c.command("effect clear @s fire_resistance");
        wait(&mut c, Wire::PlaySetHealth, |p| health(p).0 == 16.);
        assert!(has(&c, Wire::PlayDamageEvent, &damage(24)));
        c.send(SB_PLAYER_COMMAND, &[0x88, 3, 2, 0]);
        c.send(SB_PLAYER_INPUT, &[0x20]);
        wait(&mut c, Wire::PlaySetEntityData, |p| {
            p == [0x88, 3, 0, 0, 3, 255]
        });
        c.clear();
        at(&mut c, 7.5);
        wait(&mut c, Wire::PlaySetEntityData, |p| {
            p == [0x88, 3, 0, 0, 2, 255]
        });
        let wet = snapshot(&mut c, "@s");
        assert_eq!(wet["Fire"], -20);
        assert_eq!(wet["Air"], 300);
        assert_eq!(wet["Pos"], json!([7.5, 65., z(v)]));
        c.send(SB_PLAYER_INPUT, &[0]);
        wait(&mut c, Wire::PlaySetEntityData, |p| {
            p == [0x88, 3, 0, 0, 0, 255]
        });
        drop(c);
        live.stop();
    }
}

#[test]
fn magma_respects_shift_snow_thaws_and_stationary_bushes_do_not_hurt() {
    for v in ProtocolVersion::ALL {
        let bush = catalog()
            .state(&json!({"Name":"minecraft:sweet_berry_bush","Properties":{"age":"2"}}))
            .unwrap();
        let fixture = hazard_world(
            v,
            &[
                (5, 64, state("magma_block")),
                (6, 65, state("powder_snow")),
                (8, 65, bush),
            ],
        );
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        c.send(SB_PLAYER_INPUT, &[0x20]);
        at(&mut c, 5.5);
        wait(&mut c, Wire::PlaySetEntityData, |p| {
            p == [0x88, 3, 0, 0, 2, 255]
        });
        assert_eq!(snapshot(&mut c, "@s")["Health"], 20.);
        c.send(SB_PLAYER_INPUT, &[0]);
        wait(&mut c, Wire::PlayDamageEvent, |body| body == damage(20));
        at(&mut c, 6.5);
        wait(&mut c, Wire::PlaySetEntityData, |body| {
            body == [0x88, 3, 7, 1, 12, 255]
        });
        at(&mut c, 7.5);
        wait(&mut c, Wire::PlaySetEntityData, |body| {
            body == [0x88, 3, 7, 1, 0, 255]
        });
        c.clear();
        at(&mut c, 8.5);
        wait(&mut c, Wire::PlayDamageEvent, |p| p == damage(43));
        assert_eq!(snapshot(&mut c, "@s")["TicksFrozen"], 0);
        c.clear();
        assert!(!c.collect(Duration::from_millis(650), |packets| frames(
            packets,
            Wire::PlayDamageEvent.id(v)
        )
        .next()
        .is_some()));
        drop(c);
        live.stop();
    }
}

#[test]
fn blocked_paths_do_not_touch_fire_and_only_a_solid_eye_intersection_suffocates() {
    for v in ProtocolVersion::ALL {
        let fixture = hazard_world(
            v,
            &[
                (6, 65, STONE),
                (6, 66, STONE),
                (7, 65, state("fire")),
                (4, 66, state("glass")),
            ],
        );
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        c.mode(3);
        at(&mut c, 4.5);
        c.mode(0);
        assert_eq!(snapshot(&mut c, "@s")["Health"], 20.);
        c.clear();
        at(&mut c, 8.5);
        wait(&mut c, Wire::PlayPlayerPosition, |body| {
            (decode_player_position(body).unwrap().x - 5.7).abs() < 1e-6
        });
        assert_eq!(snapshot(&mut c, "@s")["Fire"], -20);
        assert!(frames(&c.seen, Wire::PlayDamageEvent.id(v))
            .next()
            .is_none());
        c.mode(3);
        at(&mut c, 6.5);
        assert_eq!(snapshot(&mut c, "@s")["Health"], 20.);
        c.mode(0);
        wait(&mut c, Wire::PlayDamageEvent, |body| body == damage(22));
        wait(&mut c, Wire::PlaySetHealth, |body| health(body).0 == 19.);
        drop(c);
        live.stop();
    }
}
