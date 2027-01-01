//! The clients inspect native packet bodies, without calling the runtime's
//! inventory codec or converting a protocol 777 response back to 776.
use super::*;
use bcore_protocol::blocks::packets::{SB_CONTAINER_CLICK, SB_CONTAINER_CLOSE, SB_PLAYER_INPUT};
use bcore_protocol::chunk::block_state;
use bcore_protocol::packet::read_varint;
use bcore_worldgen::block_entity::{ChestInventory, PendingBlockEntity};
use bcore_worldgen::loot::LootEngine;
use bcore_worldgen::structure::template::Nbt;
use std::io::Cursor;

#[path = "item_catalog.rs"]
mod catalog;
#[path = "drops.rs"]
mod drops;
#[path = "double_chest.rs"]
mod pair;
#[path = "profile.rs"]
mod profile;

const TABLE: &str = "minecraft:chests/ancient_city";
const SEED: i64 = -7254086727650229488;

fn layout(v: ProtocolVersion, table: &str, seed: i64, above: u32) -> (Fixture, BlockPos) {
    let pos = BlockPos::new(6, 65, if v == ProtocolVersion::V26_2 { -7 } else { 6 });
    let fixture = Fixture::with_layout(v, |key, column| {
        if key != (pos.chunk().x, pos.chunk().z) {
            return;
        }
        let (x, y, z) = pos.local();
        let (x, z) = (x as usize, z as usize);
        assert!(column.set(x, y, z, block_state::CHEST));
        assert!(column.set(x, y + 1, z, above));
        let tag = Nbt::Compound(
            [
                ("id".into(), Nbt::String("minecraft:chest".into())),
                ("x".into(), Nbt::Int(pos.x)),
                ("y".into(), Nbt::Int(pos.y)),
                ("z".into(), Nbt::Int(pos.z)),
                ("LootTable".into(), Nbt::String(table.into())),
                ("LootTableSeed".into(), Nbt::Long(seed)),
            ]
            .into(),
        );
        assert!(column.set_pending_block_entity(
            pos.chunk(),
            x,
            y,
            z,
            PendingBlockEntity::from_nbt(&tag)
        ));
    });
    (fixture, pos)
}

fn saved(fixture: &Fixture, pos: BlockPos) -> ChestInventory {
    let (x, y, z) = pos.local();
    let column = fixture
        .store
        .load(pos.chunk().x, pos.chunk().z)
        .unwrap()
        .unwrap();
    let local = (x as usize, y, z as usize);
    assert!(!column.pending_block_entities().contains_key(&local));
    let entity = &column.feature_block_entities()[&local];
    assert_eq!(entity.update_data, json!({}));
    let tag = entity.full_nbt().unwrap();
    assert_eq!(tag.get("LootTable"), None);
    assert_eq!(tag.get("LootTableSeed"), None);
    ChestInventory::from_nbt(
        LootEngine::vanilla_for(fixture.store.version().worldgen()).unwrap(),
        &tag,
    )
    .unwrap()
}

fn at_chest(c: &mut Client, pos: BlockPos) {
    c.move_to(6.5, 65., z(c.version));
    let player = snapshot(c, "@s");
    assert_eq!(player["Pos"], json!([6.5, 65., z(c.version)]), "{pos:?}");
    c.clear();
}

fn use_chest(c: &mut Client, pos: BlockPos, seq: i32) {
    c.clear();
    c.place(pos, 2, 0, [0.5, 0.5, 0.0625], false, seq);
    c.ack(seq);
}

fn lid(c: &mut Client, pos: BlockPos, viewers: u8) {
    let mut body = packed(pos).to_vec();
    body.extend([1, viewers]);
    encode_varint(
        if c.version == ProtocolVersion::V26_3 {
            245
        } else {
            201
        },
        &mut body,
    );
    wait(c, Wire::PlayBlockEvent, |event| event == body);
}

fn sound(c: &mut Client, opening: bool) {
    let event = if opening { 350 } else { 348 };
    wait(c, Wire::PlaySound, |packet| {
        let mut r = Cursor::new(packet);
        read_varint(&mut r).unwrap() == event && read_varint(&mut r).unwrap() == 4
    });
}

fn click(c: &mut Client, window: u8, state: u8, slot: u8, button: u8, kind: u8) {
    c.clear();
    c.send(
        SB_CONTAINER_CLICK,
        &[window, state, 0, slot, button, kind, 0, 0],
    );
}

fn open(c: &mut Client, pos: BlockPos, seq: i32, window: u8) -> Vec<Value> {
    use_chest(c, pos, seq);
    wait(c, Wire::PlayOpenScreen, |p| {
        p.starts_with(&[window, 2, 10]) && text_contains(p, "container.chest")
    });
    contents(c, window, 1)
}

fn slot(r: &mut Cursor<&[u8]>, v: ProtocolVersion) -> Value {
    let count = read_varint(r).unwrap();
    if count == 0 {
        return Value::Null;
    }
    let registry = if v == ProtocolVersion::V26_3 {
        bcore_registry::vanilla_26_3()
    } else {
        bcore_registry::vanilla()
    };
    let id = read_varint(r).unwrap() as usize;
    let mut result = json!({"id": registry.registries["ITEM"][id].key, "count":count});
    let added = read_varint(r).unwrap();
    assert_eq!(read_varint(r).unwrap(), 0);
    for _ in 0..added {
        let key = &registry.registries["DATA_COMPONENT_TYPE"][read_varint(r).unwrap() as usize].key;
        if key == "minecraft:damage" {
            result["components"][key] = json!(read_varint(r).unwrap());
            continue;
        }
        assert_eq!(key, "minecraft:enchantments");
        let mut patch = json!({});
        for _ in 0..read_varint(r).unwrap() {
            let name = match read_varint(r).unwrap() {
                28 => "minecraft:protection",
                40 => "minecraft:unbreaking",
                id => panic!("unexpected enchantment {id}"),
            };
            patch[name] = json!(read_varint(r).unwrap());
        }
        result["components"][key] = patch;
    }
    result
}

fn contents(c: &mut Client, window: u8, state: u8) -> Vec<Value> {
    let size = if window == 0 { 46 } else { 63 };
    read_contents(c, window, state, size)
}

fn read_contents(c: &mut Client, window: u8, state: u8, size: u8) -> Vec<Value> {
    let expected = [window, state, size];
    wait(c, Wire::PlayContainerSetContent, |p| {
        p.starts_with(&expected)
    });
    let packet = frames(&c.seen, Wire::PlayContainerSetContent.id(c.version))
        .find(|p| p.starts_with(&expected))
        .unwrap();
    let mut r = Cursor::new(&packet[3..]);
    let slots = (0..=size).map(|_| slot(&mut r, c.version)).collect();
    assert_eq!(r.position() as usize, packet.len() - 3);
    slots
}

fn native() -> Vec<Value> {
    let data: Value = serde_json::from_str(include_str!(
        "../../../bcore-worldgen/tests/data/chest_loot_26_3.json"
    ))
    .unwrap();
    let expected = &data["fills"][TABLE][SEED.to_string()];
    (0..64).map(|i| expected[i.to_string()].clone()).collect()
}

fn dropped_stack(c: &mut Client, expected: &Value) -> i32 {
    wait(c, Wire::PlayAddEntity, |_| true);
    let packet = frames(&c.seen, Wire::PlayAddEntity.id(c.version))
        .next()
        .unwrap();
    let id = read_varint(&mut Cursor::new(packet)).unwrap();
    let mut start = Vec::new();
    encode_varint(id, &mut start);
    start.extend([8, 7]);
    wait(c, Wire::PlaySetEntityData, |p| p.starts_with(&start));
    let packet = frames(&c.seen, Wire::PlaySetEntityData.id(c.version))
        .find(|p| p.starts_with(&start))
        .unwrap();
    let mut r = Cursor::new(&packet[start.len()..]);
    assert_eq!(slot(&mut r, c.version), *expected);
    assert_eq!(&packet[start.len() + r.position() as usize..], &[255]);
    id
}

fn walk_to_drop(c: &mut Client, id: i32) {
    let landed = |body: &[u8]| {
        let mut reader = Cursor::new(body);
        if read_varint(&mut reader).unwrap() != id || body.last() != Some(&1) {
            return None;
        }
        let pos = reader.position() as usize;
        let coord = |i| f64::from_be_bytes(body[i..i + 8].try_into().unwrap());
        Some([coord(pos), coord(pos + 8), coord(pos + 16)])
    };
    wait(c, Wire::PlayTeleportEntity, |p| landed(p).is_some());
    let [x, y, z] = frames(&c.seen, Wire::PlayTeleportEntity.id(c.version))
        .find_map(landed)
        .unwrap();
    assert_eq!(y, 65.);
    c.move_to(x, y, z);
    wait(c, Wire::PlayTakeItemEntity, |p| {
        read_varint(&mut Cursor::new(p)).unwrap() == id
    });
}

#[test]
fn death_with_a_chest_cursor_then_pickup_and_menu_throw_retain_both_enchantments() {
    for v in ProtocolVersion::ALL {
        let (fixture, pos) = layout(v, TABLE, SEED, block_state::AIR);
        let live = fixture.live();
        let mut player = Client::join_version(live.address, "Builder", 1, true, v);
        let mut peer = Client::join_version(live.address, "Viewer", 2, true, v);
        // Leave enough clear floor for scatter in any direction.
        for client in [&mut player, &mut peer] {
            at_chest(client, pos);
            client.move_to(10., 65., z(v));
            assert_eq!(snapshot(client, "@s")["Pos"], json!([10., 65., z(v)]));
        }
        let mut expected = native();
        assert_eq!(open(&mut player, pos, 1, 1), expected);
        let leggings = expected[3].take();
        click(&mut player, 1, 1, 3, 0, 0);
        assert_eq!(contents(&mut player, 1, 2)[63], leggings);
        // Keep the peer's menu open while its player inventory changes on pickup.
        assert_eq!(open(&mut peer, pos, 1, 1), expected);
        player.command("kill");
        wait(&mut player, Wire::PlayPlayerCombatKill, |_| true);
        assert!(has(&player, Wire::PlayContainerCloseClientbound, &[1]));
        assert_eq!(snapshot(&mut player, "@s")["Inventory"], json!([]));
        lid(&mut peer, pos, 1);
        let first = dropped_stack(&mut peer, &leggings);
        walk_to_drop(&mut peer, first);
        expected[54] = leggings.clone();
        assert_eq!(contents(&mut peer, 1, 2), expected);
        click(&mut peer, 1, 2, 54, 0, 1);
        expected.swap(54, 0);
        assert_eq!(contents(&mut peer, 1, 3), expected);
        click(&mut peer, 1, 3, 0, 1, 4);
        expected[0] = Value::Null;
        assert_eq!(contents(&mut peer, 1, 4), expected);
        assert_ne!(dropped_stack(&mut peer, &leggings), first);
        assert_eq!(snapshot(&mut peer, "@s")["Inventory"], json!([]));
        drop((player, peer));
        live.stop();
        assert_eq!(saved(&fixture, pos).slots().iter().flatten().count(), 11);
    }
}

#[test]
fn full_inventory_close_drops_only_the_remainder_and_keeps_the_offhand_in_sync() {
    for v in ProtocolVersion::ALL {
        let (fixture, pos) = layout(v, TABLE, SEED, block_state::AIR);
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        at_chest(&mut c, pos);
        c.command("give @s egg 14");
        c.action(6, pos, 0);
        c.command("give @s stone 2304");
        assert_eq!(
            snapshot(&mut c, "@s")["Inventory"]
                .as_array()
                .unwrap()
                .len(),
            37
        );
        let original = open(&mut c, pos, 1, 1);
        let leggings = original[3].clone();
        click(&mut c, 1, 1, 3, 0, 1);
        assert_eq!(contents(&mut c, 1, 1), original);
        c.clear();
        c.command("give @s egg 2");
        wait(&mut c, Wire::PlaySetPlayerInventory, |p| {
            p.starts_with(&[40, 16])
        });
        c.clear();
        c.command("clear @s egg");
        wait(&mut c, Wire::PlaySetPlayerInventory, |p| p == [40, 0]);
        click(&mut c, 1, 3, 3, 0, 0);
        assert_eq!(contents(&mut c, 1, 4)[63], leggings);
        c.clear();
        c.send(SB_CONTAINER_CLOSE, &[1]);
        lid(&mut c, pos, 0);
        dropped_stack(&mut c, &leggings);
        c.send(SB_CONTAINER_CLOSE, &[1]);
        let inventory = snapshot(&mut c, "@s")["Inventory"].clone();
        let items = inventory.as_array().unwrap();
        assert_eq!(items.len(), 36);
        assert!(items
            .iter()
            .all(|s| s["id"] == "minecraft:stone" && s["count"] == 64));
        assert_eq!(frames(&c.seen, Wire::PlayAddEntity.id(v)).count(), 1);
        drop(c);
        live.stop();
        assert!(saved(&fixture, pos).slots()[3].is_none());
    }
}

#[test]
fn single_chest_two_viewers_corrections_component_swaps_and_restart() {
    for v in ProtocolVersion::ALL {
        let (fixture, pos) = layout(v, TABLE, SEED, block_state::AIR);
        let live = fixture.live();
        let mut a = Client::join_version(live.address, "Builder", 1, true, v);
        let mut b = Client::join_version(live.address, "Viewer", 2, true, v);
        at_chest(&mut a, pos);
        at_chest(&mut b, pos);
        let mut expected = native();
        assert_eq!(open(&mut a, pos, 1, 1), expected);
        lid(&mut a, pos, 1);
        lid(&mut b, pos, 1);
        sound(&mut b, true);
        assert_eq!(saved(&fixture, pos).slots().iter().flatten().count(), 12);
        a.clear();
        assert_eq!(open(&mut b, pos, 1, 1), expected);
        lid(&mut a, pos, 2);
        assert_eq!(frames(&a.seen, Wire::PlaySound.id(v)).count(), 0);
        // Same state, same slot, two connections: only one can receive the stack.
        click(&mut a, 1, 1, 3, 0, 1);
        click(&mut b, 1, 1, 3, 0, 1);
        let first = contents(&mut a, 1, 2);
        let second = contents(&mut b, 1, 2);
        let (owner, other, got, other_slots) = if first[62].is_null() {
            (&mut b, &mut a, second, first)
        } else {
            (&mut a, &mut b, first, second)
        };
        let leggings = expected[3].take();
        assert_eq!(got[62], leggings);
        assert_eq!(other_slots, expected);
        assert_eq!(snapshot(other, "@s")["Inventory"], json!([]));
        assert_eq!(
            snapshot(owner, "@s")["Inventory"][0]["components"],
            leggings["components"]
        );
        for (window, state, slot) in [(0, 2, 2), (2, 2, 2), (1, 1, 2), (1, 2, 63)] {
            click(other, window, state, slot, 0, 1);
            assert_eq!(contents(other, 1, 2), expected);
        }
        other.clear();
        other.send(SB_CONTAINER_CLOSE, &[8]);
        assert_eq!(contents(other, 1, 2), expected);
        click(owner, 1, 2, 62, 40, 2);
        assert_eq!(contents(owner, 1, 3), expected);
        assert_eq!(snapshot(owner, "@s")["Inventory"][0]["Slot"], -106);
        click(owner, 1, 3, 26, 40, 2);
        expected[26] = leggings;
        assert_eq!(contents(owner, 1, 4), expected);
        assert_eq!(contents(other, 1, 3), expected);
        click(other, 1, 3, 2, 1, 0);
        expected[2]["count"] = json!(5);
        let with_cursor = contents(other, 1, 4);
        assert_eq!(with_cursor[63], expected[2]);
        assert_eq!(contents(owner, 1, 5), expected);
        other.send(SB_CONTAINER_CLOSE, &[1]);
        lid(owner, pos, 1);
        let player = snapshot(other, "@s");
        assert_eq!(
            player["Inventory"],
            json!([{"Slot":0,"id":"minecraft:soul_torch","count":5}])
        );
        owner.clear();
        owner.send(SB_CONTAINER_CLOSE, &[1]);
        lid(owner, pos, 0);
        sound(owner, false);
        assert_eq!(open(owner, pos, 2, 2), expected);
        drop((a, b));
        live.stop();
        let chest = saved(&fixture, pos);
        for (n, s) in chest.slots().iter().enumerate() {
            assert_eq!(
                s.as_ref().map_or(Value::Null, |stack| stack.to_json()),
                expected[n],
                "{v:?} slot {n}"
            );
        }
        let bytes = fixture.bytes();
        let restart = fixture.live();
        let mut fresh = Client::join_version(restart.address, "Far", 3, true, v);
        at_chest(&mut fresh, pos);
        assert_eq!(open(&mut fresh, pos, 1, 1), expected);
        drop(fresh);
        restart.stop();
        assert!(
            fixture.bytes() == bytes,
            "read-only reopen changed the saved world"
        );
    }
}

#[test]
fn blocked_unsupported_and_zero_seed_chests_preserve_the_original_pending_tag() {
    for v in ProtocolVersion::ALL {
        for (table, seed, above) in [
            (TABLE, SEED, STONE),
            ("minecraft:chests/shipwreck_map", SEED, 0),
            ("minecraft:chests/abandoned_camp_secret_chest", SEED, 0),
            (TABLE, 0, 0),
        ] {
            let (fixture, pos) = layout(v, table, seed, above);
            let before = fixture.bytes();
            let live = fixture.live();
            let mut c = Client::join_version(live.address, "Builder", 1, true, v);
            at_chest(&mut c, pos);
            use_chest(&mut c, pos, 1);
            assert!(frames(&c.seen, Wire::PlayOpenScreen.id(v)).next().is_none());
            assert!(frames(&c.seen, Wire::PlayBlockEvent.id(v)).next().is_none());
            drop(c);
            live.stop();
            assert!(fixture.bytes() == before, "unexpected write {table} {v:?}");
        }
    }
}

#[test]
fn range_mode_teleport_and_disconnect_close_windows_and_spectators_are_read_only() {
    for v in ProtocolVersion::ALL {
        let glass = bcore_registry::block_state::GLASS;
        let (fixture, pos) = layout(v, TABLE, SEED, glass);
        let live = fixture.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        let mut observer = Client::join_version(live.address, "Viewer", 2, true, v);
        at_chest(&mut c, pos);
        let before = fixture.bytes();
        c.mode(3);
        use_chest(&mut c, pos, 1);
        assert!(frames(&c.seen, Wire::PlayOpenScreen.id(v)).next().is_none());
        c.mode(0);
        c.command("give @s egg 17");
        let slots = snapshot(&mut c, "@s");
        assert_eq!(slots["Inventory"][0]["count"], 16);
        assert_eq!(slots["Inventory"][1]["count"], 1);
        c.send(SB_PLAYER_INPUT, &[0x20]);
        use_chest(&mut c, pos, 2);
        assert!(frames(&c.seen, Wire::PlayOpenScreen.id(v)).next().is_none());
        assert!(fixture.bytes() == before);
        c.send(SB_PLAYER_INPUT, &[0]);
        c.command("clear @s");
        let expected = native();
        assert_eq!(open(&mut c, pos, 3, 1), expected);
        c.mode(3);
        wait(&mut c, Wire::PlayContainerCloseClientbound, |p| p == [1]);
        lid(&mut observer, pos, 0);
        assert_eq!(open(&mut c, pos, 4, 2), expected);
        click(&mut c, 2, 1, 3, 0, 1);
        assert_eq!(contents(&mut c, 2, 1), expected);
        assert_eq!(snapshot(&mut c, "@s")["Inventory"], json!([]));
        c.mode(0);
        wait(&mut c, Wire::PlayContainerCloseClientbound, |p| p == [2]);
        assert_eq!(open(&mut c, pos, 5, 3), expected);
        c.move_to(14., 65., z(v));
        click(&mut c, 3, 1, 0, 0, 0);
        assert_eq!(contents(&mut c, 3, 1), expected);
        c.move_to(15.8, 65., z(v));
        wait(&mut c, Wire::PlayContainerCloseClientbound, |p| p == [3]);
        use_chest(&mut c, pos, 6);
        assert!(frames(&c.seen, Wire::PlayOpenScreen.id(v)).next().is_none());
        at_chest(&mut c, pos);
        assert_eq!(open(&mut c, pos, 7, 4), expected);
        c.command(&format!("tp @s 7 65 {} 90 30", z(v)));
        wait(&mut c, Wire::PlayContainerCloseClientbound, |p| p == [4]);
        wait(&mut c, Wire::PlayPlayerPosition, |_| true);
        assert_eq!(snapshot(&mut c, "@s")["Rotation"], json!([90., 30.]));
        drop(c);
        at_chest(&mut observer, pos);
        let mut witness = Client::join_version(live.address, "Far", 3, true, v);
        assert_eq!(open(&mut observer, pos, 1, 1), expected);
        lid(&mut witness, pos, 1);
        witness.clear();
        drop(observer);
        lid(&mut witness, pos, 0);
        sound(&mut witness, false);
        drop(witness);
        live.stop();
        assert_eq!(saved(&fixture, pos).slots().iter().flatten().count(), 12);
    }
}
