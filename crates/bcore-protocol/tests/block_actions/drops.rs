//! Real protocol 776 and 777 connections; parse the native packets directly.
use super::*;
use std::io::Read;

#[path = "item_damage.rs"]
mod damage;
#[path = "item_flow.rs"]
mod flow;

#[derive(Debug, PartialEq)]
pub(super) struct Spawn {
    pub id: i32,
    pub uuid: [u8; 16],
    pub(super) pos: [f64; 3],
    moving: bool,
}

fn spawn(bytes: &[u8], v: ProtocolVersion) -> Spawn {
    let mut r = Cursor::new(bytes);
    let id = read_varint(&mut r).unwrap();
    let mut uuid = [0; 16];
    r.read_exact(&mut uuid).unwrap();
    assert_eq!(uuid[6] >> 4, 4);
    assert_eq!(uuid[8] >> 6, 2);
    let registry = if v == ProtocolVersion::V26_3 {
        bcore_registry::vanilla_26_3()
    } else {
        bcore_registry::vanilla()
    };
    let index = read_varint(&mut r).unwrap() as usize;
    assert_eq!(
        registry.registries["ENTITY_TYPE"][index].key,
        "minecraft:item"
    );
    let pos = std::array::from_fn(|_| {
        let mut word = [0; 8];
        r.read_exact(&mut word).unwrap();
        f64::from_be_bytes(word)
    });
    let tail = &bytes[r.position() as usize..];
    let moving = tail[0] != 0;
    assert_eq!(tail.len(), if moving { 10 } else { 5 });
    assert_eq!(&tail[tail.len() - 4..], &[0; 4]);
    Spawn {
        id,
        uuid,
        pos,
        moving,
    }
}

pub(super) fn only_spawn(c: &Client) -> Spawn {
    let mut entities = frames(&c.seen, Wire::PlayAddEntity.id(c.version));
    let first = spawn(entities.next().unwrap(), c.version);
    assert!(entities.next().is_none());
    first
}

pub(super) fn ints(values: &[i32]) -> Vec<u8> {
    let mut buf = Vec::new();
    for &n in values {
        encode_varint(n, &mut buf);
    }
    buf
}

pub(super) fn expect_bread(c: &mut Client, id: i32, count: u8) {
    let prefix = ints(&[id, 8, 7, count.into()]);
    wait(c, Wire::PlaySetEntityData, |p| p.starts_with(&prefix));
    let body = frames(&c.seen, Wire::PlaySetEntityData.id(c.version))
        .find(|p| p.starts_with(&prefix))
        .unwrap();
    let mut r = Cursor::new(&body[prefix.len() - 1..]);
    assert_eq!(
        slot(&mut r, c.version),
        json!({"id":"minecraft:bread", "count":count})
    );
    assert_eq!(&r.get_ref()[r.position() as usize..], &[255]);
}

pub(super) fn landed(c: &mut Client, id: i32) {
    let prefix = ints(&[id]);
    wait(c, Wire::PlayTeleportEntity, |p| {
        p.starts_with(&prefix) && p.last() == Some(&1)
    });
    let packet = frames(&c.seen, Wire::PlayTeleportEntity.id(c.version))
        .find(|p| p.starts_with(&prefix))
        .unwrap();
    let data = &packet[prefix.len()..];
    assert_eq!(data.len(), 61);
    assert_ne!(&data[24..48], &[0; 24]);
}

fn assert_loaded(c: &mut Client, uuid: [u8; 16], count: u8) -> Spawn {
    wait(c, Wire::PlayAddEntity, |_| true);
    let item = only_spawn(c);
    assert_eq!(item.uuid, uuid);
    assert_eq!(item.pos[1], 65.);
    expect_bread(c, item.id, count);
    item
}

#[test]
fn negative_creative_slot_throws_require_creative_and_do_not_consume_the_hotbar() {
    let data: Value =
        serde_json::from_str(include_str!("../../data/creative_drop_26_3.json")).unwrap();
    for v in ProtocolVersion::ALL {
        let fixture = Fixture::with_layout(v, |_, _| {});
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        let mut peer = Client::join_version(live.address, "Viewer", 2, true, v);
        peer.mode(3);
        c.move_to(5.5, 65., z(v));
        c.command("give @s stone 7");
        let original = json!([{"Slot":0,"id":"minecraft:stone","count":7}]);
        assert_eq!(snapshot(&mut c, "@s")["Inventory"], original);
        let send = |c: &mut Client, name: &str| {
            let text = data[v.minecraft()]["packets"][name][2].as_str().unwrap();
            let body: Vec<_> = (0..text.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
                .collect();
            c.send(SB_SET_CREATIVE_SLOT, &body);
        };
        send(&mut c, "-1/BREAD/1");
        assert_eq!(snapshot(&mut c, "@s")["Inventory"], original);
        c.mode(1);
        send(&mut c, "-1/AIR/0");
        send(&mut c, "-999/BREAD/64");
        wait(&mut c, Wire::PlayAddEntity, |_| true);
        let bread = only_spawn(&c);
        expect_bread(&mut c, bread.id, 64);
        expect_bread(&mut peer, bread.id, 64);
        assert_eq!(only_spawn(&peer), bread);
        c.clear();
        peer.clear();
        send(&mut c, "-1/IRON_PICKAXE/1");
        if v == ProtocolVersion::V26_3 {
            let pick = json!({"id":"minecraft:iron_pickaxe","count":1,"components":{"minecraft:damage":41}});
            assert_eq!(
                dropped_stack(&mut c, &pick),
                dropped_stack(&mut peer, &pick)
            );
        }
        c.mode(0);
        send(&mut c, "-32768/BREAD/3");
        assert_eq!(snapshot(&mut c, "@s")["Inventory"], original);
        live.stop();
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 3, true, v);
        assert_eq!(snapshot(&mut c, "@s")["Inventory"], original);
        let expected = if v == ProtocolVersion::V26_3 { 2 } else { 1 };
        assert!(c.wait(|ps| frames(ps, Wire::PlayAddEntity.id(v)).count() == expected));
        let items: Vec<_> = frames(&c.seen, Wire::PlayAddEntity.id(v))
            .map(|p| spawn(p, v))
            .collect();
        assert_eq!(items.len(), expected);
        assert_eq!(items[0].uuid, bread.uuid);
        expect_bread(&mut c, items[0].id, 64);
        live.stop();
    }
}

#[test]
fn restarting_between_throws_continues_the_same_sequence_with_a_new_login_uuid() {
    for v in ProtocolVersion::ALL {
        let run = |restart| {
            let fixture = Fixture::with_layout(v, |_, _| {});
            let mut live = fixture.live();
            let mut c = Client::join_version(live.address, "Builder", 1, true, v);
            c.move_to(5.5, 65., z(v));
            c.command("give @s bread 13");
            let mut look = 0f32.to_be_bytes().to_vec();
            look.extend(21f32.to_be_bytes());
            look.push(1);
            c.send(bcore_protocol::world::SB_LOOK, &look);
            assert_eq!(snapshot(&mut c, "@s")["Rotation"], json!([0., 21.]));
            c.clear();
            c.action(4, BlockPos::ZERO, 0);
            wait(&mut c, Wire::PlayAddEntity, |_| true);
            let first = only_spawn(&c);
            expect_bread(&mut c, first.id, 1);
            landed(&mut c, first.id);
            if restart {
                live.stop();
                drop(c);
                live = fixture.live();
                c = Client::join_version(live.address, "Builder", 17, true, v);
                let restored = assert_loaded(&mut c, first.uuid, 1);
                assert_ne!(first.id, restored.id);
            }
            assert_eq!(snapshot(&mut c, "@s")["Inventory"][0]["count"], 12);
            c.clear();
            c.action(3, BlockPos::ZERO, 0);
            wait(&mut c, Wire::PlayAddEntity, |_| true);
            let second = only_spawn(&c);
            expect_bread(&mut c, second.id, 12);
            assert_ne!(first.uuid, second.uuid);
            assert_ne!(first.pos, second.pos);
            assert_eq!(snapshot(&mut c, "@s")["Inventory"], json!([]));
            live.stop();
            [first.pos, second.pos]
        };
        assert_eq!(run(false), run(true));
    }
}

#[test]
fn spectator_death_keeps_personal_items_without_spawning_entities() {
    for v in ProtocolVersion::ALL {
        let fixture = Fixture::with_layout(v, |_, _| {});
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        c.command("give @s bread 13");
        c.mode(3);
        c.command("kill");
        wait(&mut c, Wire::PlayPlayerCombatKill, |_| true);
        let dead = snapshot(&mut c, "@s");
        assert_eq!(dead["Health"], 0.);
        assert_eq!(dead["Inventory"][0]["count"], 13);
        assert_eq!(frames(&c.seen, Wire::PlayAddEntity.id(v)).count(), 0);
        live.stop();
        assert!(!fixture.root.join("bcore-items.dat").exists());
    }
}

#[test]
fn late_merge_then_two_pickups_across_three_restarts_preserve_one_stack() {
    for v in ProtocolVersion::ALL {
        let fixture = Fixture::with_layout(v, |_, _| {});
        let before = fixture.bytes();
        let first = fixture.live();
        let mut a = Client::join_version(first.address, "Builder", 1, true, v);
        let mut b = Client::join_version(first.address, "Viewer", 2, true, v);
        a.move_to(5.5, 65., z(v));
        a.command("give @s bread 13");
        assert_eq!(snapshot(&mut a, "@s")["Inventory"][0]["count"], 13);
        b.command("give @s bread 60");
        b.command("give @s stone 2240");
        assert_eq!(
            snapshot(&mut b, "@s")["Inventory"]
                .as_array()
                .unwrap()
                .len(),
            36
        );
        a.clear();
        b.clear();
        a.action(4, BlockPos::ZERO, 0);
        wait(&mut a, Wire::PlayAddEntity, |_| true);
        let single = only_spawn(&a);
        assert!(single.moving);
        expect_bread(&mut a, single.id, 1);
        expect_bread(&mut b, single.id, 1);
        assert_eq!(only_spawn(&b), single);
        landed(&mut a, single.id);
        for c in [&mut a, &mut b] {
            c.clear();
        }
        a.action(3, BlockPos::ZERO, 0);
        wait(&mut a, Wire::PlayAddEntity, |_| true);
        let larger = only_spawn(&a);
        assert_ne!(larger.uuid, single.uuid);
        assert!(larger.moving);
        for c in [&mut a, &mut b] {
            expect_bread(c, larger.id, 12);
            expect_bread(c, larger.id, 13);
            wait(c, Wire::PlayRemoveEntities, |p| p == ints(&[1, single.id]));
            assert_eq!(only_spawn(c), larger);
            assert_eq!(frames(&c.seen, Wire::PlayTakeItemEntity.id(v)).count(), 0);
        }
        assert_eq!(snapshot(&mut a, "@s")["Inventory"], json!([]));
        first.stop();
        drop((a, b));
        assert!(std::fs::read(fixture.root.join("bcore-items.dat"))
            .unwrap()
            .starts_with(&[31, 139, 8]));

        let second = fixture.live();
        let mut a = Client::join_version(second.address, "Builder", 3, true, v);
        let item = assert_loaded(&mut a, larger.uuid, 13);
        assert_ne!(larger.id, item.id);
        let mut b = Client::join_version(second.address, "Viewer", 4, true, v);
        assert_eq!(assert_loaded(&mut b, larger.uuid, 13).id, item.id);
        let [x, y, z] = item.pos;
        b.move_to(x, y, z);
        wait(&mut b, Wire::PlayTakeItemEntity, |p| {
            p == ints(&[item.id, 392, 4])
        });
        expect_bread(&mut a, item.id, 9);
        expect_bread(&mut b, item.id, 9);
        assert_eq!(snapshot(&mut b, "@s")["Inventory"][0]["count"], 64);
        assert_eq!(frames(&a.seen, Wire::PlayTakeItemEntity.id(v)).count(), 0);
        second.stop();
        drop((a, b));

        let third = fixture.live();
        let mut b = Client::join_version(third.address, "Viewer", 5, true, v);
        let item = assert_loaded(&mut b, larger.uuid, 9);
        let mut a = Client::join_version(third.address, "Builder", 6, true, v);
        assert_eq!(assert_loaded(&mut a, larger.uuid, 9).id, item.id);
        a.move_to(x, y, z);
        wait(&mut a, Wire::PlayTakeItemEntity, |p| {
            p == ints(&[item.id, 392, 9])
        });
        for c in [&mut a, &mut b] {
            wait(c, Wire::PlayRemoveEntities, |p| p == ints(&[1, item.id]));
        }
        third.stop();
        drop((a, b));

        let last = fixture.live();
        for (index, name, count) in [(7, "Builder", 9), (8, "Viewer", 64)] {
            let mut c = Client::join_version(last.address, name, index, true, v);
            assert_eq!(
                snapshot(&mut c, "@s")["Inventory"][0],
                json!({"id":"minecraft:bread", "Slot":0, "count":count})
            );
            assert_eq!(frames(&c.seen, Wire::PlayAddEntity.id(v)).count(), 0);
        }
        last.stop();
        assert!(fixture.bytes() == before);
    }
}

#[test]
fn throwing_an_enchanted_chest_slot_preserves_the_patch_until_pickup_after_restart() {
    for v in ProtocolVersion::ALL {
        let (fixture, pos) = layout(v, TABLE, SEED, block_state::AIR);
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        at_chest(&mut c, pos);
        c.move_to(10., 65., z(v));
        let legs = open(&mut c, pos, 1, 1)[3].clone();
        assert_eq!(legs, native()[3]);
        click(&mut c, 1, 1, 3, 1, 4);
        assert!(contents(&mut c, 1, 2)[3].is_null());
        let id = dropped_stack(&mut c, &legs);
        let original = only_spawn(&c);
        landed(&mut c, id);
        live.stop();
        drop(c);
        assert!(saved(&fixture, pos).slots()[3].is_none());
        let after = fixture.bytes();
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 2, true, v);
        let id = dropped_stack(&mut c, &legs);
        let restored = only_spawn(&c);
        assert_eq!(restored.uuid, original.uuid);
        assert_ne!(id, original.id);
        let [x, y, z] = restored.pos;
        assert_eq!(y, 65.);
        c.move_to(x, y, z);
        wait(&mut c, Wire::PlayTakeItemEntity, |p| {
            p == ints(&[id, 392, 1])
        });
        assert_eq!(contents(&mut c, 0, 2)[36], legs);
        live.stop();
        drop(c);
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 3, true, v);
        assert_eq!(contents(&mut c, 0, 1)[36], legs);
        assert_eq!(
            snapshot(&mut c, "@s")["Inventory"][0]["components"],
            legs["components"]
        );
        assert_eq!(frames(&c.seen, Wire::PlayAddEntity.id(v)).count(), 0);
        live.stop();
        assert!(fixture.bytes() == after);
    }
}
