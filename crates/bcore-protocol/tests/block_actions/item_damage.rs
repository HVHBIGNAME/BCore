//! Two clients observe the same entity IDs and damage on unmodified 776/777 frames.
use super::*;
use bcore_protocol::world::SB_LOOK;
use bcore_worldgen::block_predicate::catalog;

fn field(v: ProtocolVersion) -> Fixture {
    let start = z(v).floor() as i32;
    Fixture::with_layout(v, |pos, col| {
        for (x, distance, name) in [
            (4, 2, "fire"),
            (6, 2, "lava"),
            (8, 2, "cactus"),
            (10, 2, "fire"),
            (10, 4, "water"),
            (12, 2, "soul_fire"),
        ] {
            let bz = start + distance;
            if pos == (0, bz.div_euclid(16)) {
                let id = catalog().default_state(name).unwrap();
                assert!(col.set(x, 65, bz.rem_euclid(16) as usize, id));
            }
        }
    })
}

pub(super) fn throw(c: &mut Client, x: f64, pitch: f32, item: &str) -> Spawn {
    c.mode(3);
    // The first 777 move from (0,0) must fit the 10-block tick budget.
    c.move_to(6.5, 65., z(c.version));
    assert_eq!(snapshot(c, "@s")["Pos"], json!([6.5, 65., z(c.version)]));
    c.move_to(x, 65., z(c.version));
    c.mode(0);
    let mut look = 0f32.to_be_bytes().to_vec();
    look.extend(pitch.to_be_bytes());
    look.push(1);
    c.send(SB_LOOK, &look);
    c.command(&format!("give @s {item} 3"));
    let before = snapshot(c, "@s");
    assert_eq!(before["Rotation"], json!([0., pitch]));
    assert_eq!(before["Pos"], json!([x, 65., z(c.version)]));
    assert_eq!(
        before["Inventory"],
        json!([{"Slot":0,"id":format!("minecraft:{item}"),"count":3}])
    );
    c.clear();
    c.action(3, BlockPos::ZERO, 0);
    wait(c, Wire::PlayAddEntity, |_| true);
    let entity = only_spawn(c);
    let prefix = ints(&[entity.id, 8, 7]);
    wait(c, Wire::PlaySetEntityData, |p| p.starts_with(&prefix));
    let body = frames(&c.seen, Wire::PlaySetEntityData.id(c.version))
        .find(|p| p.starts_with(&prefix))
        .unwrap();
    let mut r = Cursor::new(&body[prefix.len()..]);
    assert_eq!(
        slot(&mut r, c.version),
        json!({"id":format!("minecraft:{item}"),"count":3})
    );
    assert_eq!(&r.get_ref()[r.position() as usize..], &[255]);
    entity
}

fn flags(id: i32, active: bool) -> Vec<u8> {
    let mut data = ints(&[id, 0, 0, i32::from(active)]);
    data.push(255);
    data
}

fn sound(c: &Client, burn: bool) -> bool {
    let offset = if c.version == ProtocolVersion::V26_3 {
        4
    } else {
        0
    };
    let id = if burn { 696 } else { 701 };
    let prefix = ints(&[id + offset, 8]);
    frames(&c.seen, Wire::PlaySound.id(c.version)).any(|p| {
        let Some(data) = p.strip_prefix(prefix.as_slice()) else {
            return false;
        };
        assert_eq!(data.len(), 28);
        let volume = f32::from_be_bytes(data[12..16].try_into().unwrap());
        let pitch = f32::from_be_bytes(data[16..20].try_into().unwrap());
        if burn {
            assert_eq!(volume, 0.4);
            assert!((2.0..=2.4).contains(&pitch));
        } else {
            assert_eq!(volume, 0.7);
            assert!((1.2..=2.0).contains(&pitch));
        }
        true
    })
}

#[test]
fn fire_soul_fire_lava_and_cactus_remove_items_for_both_viewers_without_pickup() {
    for v in ProtocolVersion::ALL {
        let fixture = field(v);
        let initial = fixture.bytes();
        let live = fixture.live();
        let mut a = Client::join_version(live.address, "Builder", 1, true, v);
        let mut b = Client::join_version(live.address, "Viewer", 2, true, v);
        b.mode(3);
        b.move_to(6.5, 65., z(v));
        for (x, name) in [
            (4.5, "bread"),
            (6.5, "bread"),
            (8.5, "netherite_ingot"),
            (12.5, "nether_star"),
        ] {
            b.clear();
            let spawn = throw(&mut a, x, 21., name);
            let id = spawn.id;
            for c in [&mut a, &mut b] {
                wait(c, Wire::PlayRemoveEntities, |p| p == ints(&[1, id]));
                assert_eq!(only_spawn(c), spawn);
                assert_eq!(frames(&c.seen, Wire::PlayRemoveEntities.id(v)).count(), 1);
                assert_eq!(frames(&c.seen, Wire::PlayTakeItemEntity.id(v)).count(), 0);
                assert_eq!(has(c, Wire::PlaySetEntityData, &flags(id, true)), x == 4.5);
                assert_eq!(sound(c, true), x == 6.5);
                assert!(frames(&c.seen, Wire::PlaySetEntityMotion.id(v))
                    .any(|p| p.starts_with(&ints(&[id]))));
            }
            assert_eq!(snapshot(&mut a, "@s")["Inventory"], json!([]));
        }
        live.stop();
        drop((a, b));
        let reload = fixture.live();
        let mut a = Client::join_version(reload.address, "Builder", 3, true, v);
        assert_eq!(snapshot(&mut a, "@s")["Inventory"], json!([]));
        assert_eq!(frames(&a.seen, Wire::PlayAddEntity.id(v)).count(), 0);
        reload.stop();
        assert!(fixture.bytes() == initial);
    }
}

#[test]
fn a_burning_stack_reloads_with_the_same_uuid_and_expires_in_air() {
    for v in ProtocolVersion::ALL {
        let fixture = field(v);
        let live = fixture.live();
        let mut a = Client::join_version(live.address, "Builder", 1, true, v);
        let original = throw(&mut a, 4.5, -15., "bread");
        wait(&mut a, Wire::PlaySetEntityData, |p| {
            p == flags(original.id, true)
        });
        landed(&mut a, original.id);
        live.stop();
        drop(a);
        let next = fixture.live();
        let mut a = Client::join_version(next.address, "Builder", 2, true, v);
        wait(&mut a, Wire::PlayAddEntity, |_| true);
        let restored = only_spawn(&a);
        assert_eq!(restored.uuid, original.uuid);
        assert_ne!(restored.id, original.id);
        let prefix = ints(&[restored.id, 0, 0, 1, 8, 7]);
        wait(&mut a, Wire::PlaySetEntityData, |p| p.starts_with(&prefix));
        wait(&mut a, Wire::PlayRemoveEntities, |p| {
            p == ints(&[1, restored.id])
        });
        assert_eq!(frames(&a.seen, Wire::PlayTakeItemEntity.id(v)).count(), 0);
        assert_eq!(snapshot(&mut a, "@s")["Inventory"], json!([]));
        next.stop();
    }
}

#[test]
fn water_clears_the_shared_flag_and_the_damaged_stack_remains_collectible() {
    for v in ProtocolVersion::ALL {
        let fixture = field(v);
        let live = fixture.live();
        let mut a = Client::join_version(live.address, "Builder", 1, true, v);
        let item = throw(&mut a, 10.5, -15., "bread");
        let id = item.id;
        wait(&mut a, Wire::PlaySetEntityData, |p| p == flags(id, false));
        assert!(has(&a, Wire::PlaySetEntityData, &flags(id, true)));
        assert!(sound(&a, false));
        a.command("effect give @s fire_resistance infinite 0 true");
        a.move_to(10.5, 65., z(v) + 4.);
        wait(&mut a, Wire::PlayTakeItemEntity, |p| {
            p == ints(&[id, 392, 3])
        });
        assert_eq!(
            snapshot(&mut a, "@s")["Inventory"],
            json!([{"Slot":0,"count":3,"id":"minecraft:bread"}])
        );
        live.stop();
    }
}

#[test]
fn fire_resistant_stack_in_lava_survives_restart_and_pickup() {
    for v in ProtocolVersion::ALL {
        let fixture = field(v);
        let live = fixture.live();
        let mut a = Client::join_version(live.address, "Builder", 1, true, v);
        let item = throw(&mut a, 6.5, 21., "netherite_ingot");
        landed(&mut a, item.id);
        assert!(!has(&a, Wire::PlaySetEntityData, &flags(item.id, true)));
        assert!(!sound(&a, true));
        live.stop();
        drop(a);
        let next = fixture.live();
        let mut a = Client::join_version(next.address, "Builder", 2, true, v);
        wait(&mut a, Wire::PlayAddEntity, |_| true);
        let restored = only_spawn(&a);
        assert_eq!(restored.uuid, item.uuid);
        a.command("effect give @s fire_resistance infinite 0 true");
        a.move_to(6.5, 65., z(v) + 2.);
        wait(&mut a, Wire::PlayTakeItemEntity, |p| {
            p == ints(&[restored.id, 392, 3])
        });
        assert_eq!(
            snapshot(&mut a, "@s")["Inventory"],
            json!([{"Slot":0,"count":3,"id":"minecraft:netherite_ingot"}])
        );
        assert!(!has(&a, Wire::PlaySetEntityData, &flags(restored.id, true)));
        assert!(!sound(&a, true));
        next.stop();
    }
}
