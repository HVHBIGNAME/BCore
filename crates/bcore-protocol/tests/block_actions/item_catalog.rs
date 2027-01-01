//! Live inventory actions use native item IDs. Inspect replies with the client's registry.
use super::*;

const NEW: ProtocolVersion = ProtocolVersion::V26_3;

fn cushions(n: u8) -> Value {
    json!({"id":"minecraft:blue_cushion", "count":n})
}

fn transfer_and_throw(f: &Fixture, pos: BlockPos, chest: &mut [Value]) -> drops::Spawn {
    let live = f.live();
    let mut a = Client::join_version(live.address, "Builder", 1, true, NEW);
    let mut b = Client::join_version(live.address, "Viewer", 2, true, NEW);
    for c in [&mut a, &mut b] {
        at_chest(c, pos);
        c.move_to(10., 65., z(NEW));
        assert_eq!(snapshot(c, "@s")["Pos"], json!([10., 65., z(NEW)]));
    }
    a.command("give @s blue_cushion 13");
    a.command("give @s poplar_boat");
    let mut builder = chest.to_vec();
    builder[54] = cushions(13);
    builder[55] = json!({"id":"minecraft:poplar_boat", "count":1});
    assert_eq!(open(&mut a, pos, 1, 1), builder);
    assert_eq!(open(&mut b, pos, 1, 1), chest);
    assert!(chest[0].is_null());
    click(&mut a, 1, 1, 54, 0, 1);
    builder.swap(54, 0);
    chest[0] = cushions(13);
    assert_eq!(contents(&mut a, 1, 2), builder);
    assert_eq!(contents(&mut b, 1, 2), chest);

    click(&mut b, 1, 2, 0, 1, 0);
    chest[0] = cushions(6);
    builder[0] = cushions(6);
    let mut viewer = chest.to_vec();
    viewer[63] = cushions(7);
    assert_eq!(contents(&mut a, 1, 3), builder);
    assert_eq!(contents(&mut b, 1, 3), viewer);
    click(&mut b, 1, 3, 54, 0, 0);
    viewer.swap(63, 54);
    assert_eq!(contents(&mut b, 1, 4), viewer);
    a.clear();
    click(&mut b, 1, 4, 54, 1, 4);
    assert_eq!(contents(&mut b, 1, 5), chest);
    let id = dropped_stack(&mut b, &cushions(7));
    assert_eq!(dropped_stack(&mut a, &cushions(7)), id);
    let original = drops::only_spawn(&a);
    assert_eq!(drops::only_spawn(&b), original);
    drops::landed(&mut b, id);
    assert_eq!(snapshot(&mut b, "@s")["Inventory"], json!([]));
    live.stop();
    original
}

#[test]
fn exclusive_stack_passes_between_two_viewers_then_restarts_on_the_ground_and_in_a_chest() {
    let (f, pos) = layout(NEW, TABLE, SEED, block_state::AIR);
    let mut chest = native();
    let original = transfer_and_throw(&f, pos, &mut chest);
    for (index, item) in saved(&f, pos).slots().iter().enumerate() {
        assert_eq!(
            item.as_ref().map(|s| s.to_json()).unwrap_or_default(),
            chest[index]
        );
    }
    let after = f.bytes();
    let live = f.live();
    let mut a = Client::join_version(live.address, "Builder", 3, true, NEW);
    let mut b = Client::join_version(live.address, "Viewer", 4, true, NEW);
    let id = dropped_stack(&mut a, &cushions(7));
    assert_eq!(dropped_stack(&mut b, &cushions(7)), id);
    let restored = drops::only_spawn(&b);
    assert_eq!(restored.uuid, original.uuid);
    assert_ne!(id, original.id);
    assert_eq!(drops::only_spawn(&a).id, id);
    let [x, y, z] = restored.pos;
    assert_eq!(y, 65.);
    b.move_to(x, y, z);
    wait(&mut b, Wire::PlayTakeItemEntity, |p| {
        p == drops::ints(&[id, 392, 7])
    });
    for c in [&mut a, &mut b] {
        wait(c, Wire::PlayRemoveEntities, |p| p == drops::ints(&[1, id]));
    }
    assert_eq!(contents(&mut b, 0, 2)[36], cushions(7));
    assert_eq!(frames(&a.seen, Wire::PlayTakeItemEntity.id(NEW)).count(), 0);
    live.stop();
    drop((a, b));

    let live = f.live();
    let boat = json!([{"Slot":1,"id":"minecraft:poplar_boat","count":1}]);
    let taken = json!([{"Slot":0,"id":"minecraft:blue_cushion","count":7}]);
    for (name, uuid, expected) in [("Builder", 5, boat), ("Viewer", 6, taken)] {
        let mut c = Client::join_version(live.address, name, uuid, true, NEW);
        assert_eq!(snapshot(&mut c, "@s")["Inventory"], expected);
        assert_eq!(frames(&c.seen, Wire::PlayAddEntity.id(NEW)).count(), 0);
    }
    let mut c = Client::join_version(live.address, "Far", 7, true, NEW);
    at_chest(&mut c, pos);
    assert_eq!(open(&mut c, pos, 1, 1), chest);
    live.stop();
    assert!(f.bytes() == after);
}

fn creative(c: &mut Client, name: &str, count: u8, expected: &Value) {
    let id = bcore_registry::registry_id_26_3("ITEM", name).unwrap();
    let mut body = vec![0, 36, count];
    encode_varint(id as i32, &mut body);
    body.extend([0, 0]);
    c.clear();
    c.send(SB_SET_CREATIVE_SLOT, &body);
    wait(c, Wire::PlaySetPlayerInventory, |packet| {
        let mut reader = Cursor::new(packet);
        read_varint(&mut reader).unwrap() == 0
            && slot(&mut reader, NEW) == *expected
            && reader.position() as usize == packet.len()
    });
}

#[test]
fn creative_patches_require_creative_mode_and_survive_restart() {
    let fixture = Fixture::with_layout(NEW, |_, _| {});
    let input: Value =
        serde_json::from_str(include_str!("../../data/creative_patch_26_3.json")).unwrap();
    let chest: Value = serde_json::from_str(include_str!(
        "../../../bcore-worldgen/tests/data/chest_loot_26_3.json"
    ))
    .unwrap();
    let live = fixture.live();
    let mut c = Client::join_version(live.address, "Builder", 1, true, NEW);
    let decode = |row: &Value| {
        let text = row[2].as_str().unwrap();
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect::<Vec<_>>()
    };
    let packets = &input["26.3"]["packets"];
    c.clear();
    c.send(SB_SET_CREATIVE_SLOT, &decode(&packets["minecraft:damage"]));
    wait(&mut c, Wire::PlaySetPlayerInventory, |p| p == [0, 0]);
    c.mode(1);
    let mut expected = Vec::new();
    for (i, (key, sample)) in chest["samples"].as_object().unwrap().iter().enumerate() {
        let mut data = decode(&packets[key]);
        data[1] += i as u8;
        let mut reply = decode(&chest["26.3"]["packets"][key]);
        reply[0] = i as u8;
        c.clear();
        c.send(SB_SET_CREATIVE_SLOT, &data);
        wait(&mut c, Wire::PlaySetPlayerInventory, |p| p == reply);
        let mut item = sample.clone();
        item["Slot"] = json!(i);
        expected.push(item);
    }
    assert_eq!(snapshot(&mut c, "@s")["Inventory"], json!(expected));
    live.stop();
    drop(c);
    let next = fixture.live();
    let mut c = Client::join_version(next.address, "Builder", 2, true, NEW);
    assert_eq!(snapshot(&mut c, "@s")["Inventory"], json!(expected));
    drop(c);
    next.stop();
}

#[test]
fn creative_limits_and_exclusive_hashes_preserve_the_actual_slot_and_cursor() {
    let f = Fixture::with_layout(NEW, |_, _| {});
    let before = f.bytes();
    let live = f.live();
    let mut c = Client::join_version(live.address, "Builder", 1, true, NEW);
    c.mode(1);
    for (key, count) in [
        ("minecraft:poplar_planks", 64),
        ("minecraft:poplar_boat", 1),
        ("minecraft:blue_cushion", 16),
    ] {
        let expected = json!({"id":key,"count":count});
        creative(&mut c, key, count, &expected);
        if count < 64 {
            creative(&mut c, key, count + 1, &expected);
        }
        for key in [
            "minecraft:furnace",
            "minecraft:poplar_sign",
            "minecraft:poplar_hanging_sign",
            "minecraft:poplar_shelf",
        ] {
            creative(&mut c, key, 1, &expected);
        }
    }
    c.mode(0);
    let data: Value = serde_json::from_str(include_str!(
        "../../../bcore-worldgen/tests/data/item_catalog_26_3.json"
    ))
    .unwrap();
    let hex = data["26.3"]["exclusive"][2].as_str().unwrap();
    let native: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|n| u8::from_str_radix(&hex[n..n + 2], 16).unwrap())
        .collect();
    // The client claims planks and 777-only component hashes in both predictions.
    // Use the live state ID and a right-click to split the actual cushions.
    let mut input = vec![0, 1, 0, 36, 1];
    input.extend_from_slice(&native[6..]);
    for _ in 0..2 {
        c.clear();
        c.send(SB_CONTAINER_CLICK, &input);
        let view = contents(&mut c, 0, 2);
        assert_eq!(view[36], json!({"id":"minecraft:blue_cushion","count":8}));
        assert_eq!(view[46], view[36]);
        assert_eq!(view.iter().filter(|s| !s.is_null()).count(), 2);
    }
    c.send(SB_CONTAINER_CLOSE, &[0]);
    assert_eq!(contents(&mut c, 0, 3)[36]["count"], 16);
    drop(c);
    live.stop();
    assert_eq!(f.bytes(), before);
    let next = f.live();
    let mut c = Client::join_version(next.address, "Builder", 2, true, NEW);
    assert_eq!(
        contents(&mut c, 0, 1)[36],
        json!({"id":"minecraft:blue_cushion","count":16})
    );
    drop(c);
    next.stop();
}

#[test]
fn commands_split_new_stacks_and_preserve_shared_keys_on_both_protocols() {
    for v in ProtocolVersion::ALL {
        let f = Fixture::with_layout(v, |_, _| {});
        let before = f.bytes();
        let live = f.live();
        let mut c = Client::join_version(live.address, "Builder", 1, true, v);
        c.command("give @s bread 3");
        for request in [
            "poplar_boat 2",
            "red_cushion 17",
            "minecraft:poplar_sign 16",
            "poplar_planks 65",
        ] {
            c.command(&format!("give @s {request}"));
        }
        let mut expected = vec![json!({"Slot":0,"id":"minecraft:bread","count":3})];
        if v == NEW {
            for (slot, key, count) in [
                (1, "poplar_boat", 1),
                (2, "poplar_boat", 1),
                (3, "red_cushion", 16),
                (4, "red_cushion", 1),
                (5, "poplar_sign", 16),
                (6, "poplar_planks", 64),
                (7, "poplar_planks", 1),
            ] {
                expected.push(json!({"Slot":slot,"id":format!("minecraft:{key}"),"count":count}));
            }
        } else {
            wait(&mut c, Wire::PlaySystemChat, |p| {
                text_contains(p, "Неизвестный предмет")
            });
        }
        c.command("clear @s red_cushion 0");
        c.command("give @s poplar_boat 37");
        assert_eq!(snapshot(&mut c, "@s")["Inventory"], json!(expected));
        c.command("clear @s minecraft:red_cushion 16");
        if v == NEW {
            expected.remove(3);
        }
        assert_eq!(snapshot(&mut c, "@s")["Inventory"], json!(expected));
        drop(c);
        live.stop();
        let next = f.live();
        let mut c = Client::join_version(next.address, "Builder", 2, true, v);
        let view = contents(&mut c, 0, 1);
        for entry in &expected {
            let slot = entry["Slot"].as_u64().unwrap() as usize;
            assert_eq!(
                view[slot + 36],
                json!({"id":entry["id"],"count":entry["count"]})
            );
        }
        assert_eq!(snapshot(&mut c, "@s")["Inventory"], json!(expected));
        drop(c);
        next.stop();
        assert_eq!(f.bytes(), before);
    }
}
