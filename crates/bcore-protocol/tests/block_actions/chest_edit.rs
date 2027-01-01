//! Compare both sockets with the captured state IDs. The wire representation
//! is independent of the internal IDs read back from the two saved columns.
use super::*;
use bcore_protocol::blocks::packets::CB_BLOCK_DESTRUCTION;
use bcore_protocol::world::SB_LOOK;
use std::sync::OnceLock;

fn state(kind: ChestKind, facing: &str, side: &str, wet: bool) -> u32 {
    StructureAssets::bundled()
        .blocks
        .parse_state(&format!(
            "{}[facing={facing},type={side},waterlogged={wet}]",
            kind.id()
        ))
        .unwrap()
}

fn wire_state(v: ProtocolVersion, internal: u32) -> i32 {
    static DATA: OnceLock<Value> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        serde_json::from_slice(include_bytes!(
            "../../../bcore-worldgen/tests/data/chest_edit_26_3.json"
        ))
        .unwrap()
    });
    let i = data["26.2"]["ids"]
        .as_array()
        .unwrap()
        .iter()
        .position(|n| n == internal)
        .unwrap();
    data[v.minecraft()]["ids"][i].as_i64().unwrap() as i32
}

fn published(f: &Fixture, c: &mut Client, pos: BlockPos, expected: u32) {
    assert_eq!(f.read(pos), expected, "{:?} {pos:?}", c.version);
    let mut data = packed(pos).to_vec();
    encode_varint(wire_state(c.version, expected), &mut data);
    wait(c, Wire::PlayBlockUpdate, |p| p == data);
}

fn destruction(c: &mut Client, pos: BlockPos, state: u32) {
    let mut data = 2001i32.to_be_bytes().to_vec();
    data.extend(packed(pos));
    data.extend(wire_state(c.version, state).to_be_bytes());
    data.push(0);
    wait(c, Wire::PlayLevelEvent, |p| p == data);
    assert_eq!(
        frames(&c.seen, Wire::PlayLevelEvent.id(c.version))
            .filter(|p| **p == data)
            .count(),
        1
    );
}

fn place_sound(c: &mut Client, pos: BlockPos) {
    let mut prefix = Vec::new();
    encode_varint(
        if c.version == ProtocolVersion::V26_2 {
            1857
        } else {
            1861
        },
        &mut prefix,
    );
    prefix.push(4);
    for coord in [pos.x, pos.y, pos.z] {
        prefix.extend((coord * 8 + 4).to_be_bytes());
    }
    prefix.extend(1f32.to_be_bytes());
    prefix.extend(0.8f32.to_be_bytes());
    wait(c, Wire::PlaySound, |p| {
        p.starts_with(&prefix) && p.len() == prefix.len() + 8
    });
}

fn look(c: &mut Client, yaw: f32, shift: bool) {
    let mut data = yaw.to_be_bytes().to_vec();
    data.extend(30f32.to_be_bytes());
    data.push(1);
    c.send(SB_LOOK, &data);
    c.send(SB_PLAYER_INPUT, &[if shift { 0x20 } else { 0 }]);
}

fn place(c: &mut Client, pos: BlockPos, hand: u8, seq: i32) {
    c.clear();
    c.place(
        pos - BlockPos::new(0, 1, 0),
        1,
        hand,
        [0.5, 1., 0.5],
        false,
        seq,
    );
    c.ack(seq);
}

fn first_stacks(c: &mut Client, count: usize) -> Vec<Value> {
    let v = c.version;
    let spawns = Wire::PlayAddEntity.id(v);
    assert!(c.wait(|ps| frames(ps, spawns).count() >= count));
    let ids: Vec<_> = frames(&c.seen, spawns)
        .map(|p| read_varint(&mut Cursor::new(p)).unwrap())
        .collect();
    assert_eq!(ids.len(), count);
    let mut stacks = Vec::new();
    for id in ids {
        let mut prefix = vec![];
        encode_varint(id, &mut prefix);
        prefix.extend([8, 7]);
        wait(c, Wire::PlaySetEntityData, |p| p.starts_with(&prefix));
        let data = frames(&c.seen, Wire::PlaySetEntityData.id(v))
            .find(|p| p.starts_with(&prefix))
            .unwrap();
        let mut r = Cursor::new(&data[prefix.len()..]);
        stacks.push(slot(&mut r, v));
        assert_eq!(&r.get_ref()[r.position() as usize..], &[255]);
    }
    stacks
}

fn absent(f: &Fixture, pos: BlockPos) {
    let col = f.store.load(pos.chunk().x, pos.chunk().z).unwrap().unwrap();
    let (x, y, z) = pos.local();
    let key = (x as usize, y, z as usize);
    assert!(!col.pending_block_entities().contains_key(&key));
    assert!(!col.feature_block_entities().contains_key(&key));
    assert!(!col.block_entities().contains_key(&key));
}

#[test]
fn creative_hitboxes_water_third_neighbor_and_mixed_kinds_follow_both_registries() {
    for v in ProtocolVersion::ALL {
        let [right, left] = positions(v);
        let third = right + BlockPos::new(1, 0, 0);
        let f = Fixture::with_layout(v, |key, col| {
            if key == (1, right.chunk().z) {
                assert!(col.set(0, 65, right.local().2 as usize, WATER));
            }
        });
        let original = f.bytes();
        let live = f.live();
        let mut a = Client::join_version(live.address, "Builder", 1, true, v);
        let mut b = Client::join_version(live.address, "Viewer", 2, true, v);
        approach(&mut a);
        approach(&mut b);
        a.mode(1);
        a.hotbar(0, ChestKind::Normal.id());
        look(&mut a, 0., false);
        let underfoot = BlockPos::new(14, 65, z(v).floor() as i32);
        place(&mut a, underfoot, 0, 1);
        published(&f, &mut a, underfoot, block_state::AIR);
        let center = f64::from(left.z) + 0.5;
        b.move_to(15.5, 65., center);
        assert_eq!(snapshot(&mut b, "@s")["Pos"], json!([15.5, 65., center]));
        b.clear();
        place(&mut a, left, 0, 2);
        published(&f, &mut a, left, block_state::AIR);
        assert!(f.bytes() == original);
        // 0.05 blocks inside the cell still leaves the 1/16 inset clear.
        b.move_to(14.75, 65., center);
        assert_eq!(snapshot(&mut b, "@s")["Pos"], json!([14.75, 65., center]));
        assert_eq!(frames(&b.seen, Wire::PlaySound.id(v)).count(), 0);
        place(&mut a, left, 0, 3);
        for c in [&mut a, &mut b] {
            published(&f, c, left, block_state::CHEST);
        }
        place_sound(&mut b, left);
        assert_eq!(frames(&a.seen, Wire::PlaySound.id(v)).count(), 0);
        b.mode(3);
        b.move_to(15.95, 65., center);
        assert_eq!(snapshot(&mut b, "@s")["Pos"], json!([15.95, 65., center]));
        b.clear();
        place(&mut a, right, 0, 4);
        let wet = state(ChestKind::Normal, "north", "right", true);
        let dry = state(ChestKind::Normal, "north", "left", false);
        for c in [&mut a, &mut b] {
            published(&f, c, right, wet);
            published(&f, c, left, dry);
        }
        place_sound(&mut b, right);
        place(&mut a, third, 0, 5);
        published(&f, &mut b, third, block_state::CHEST);
        assert_eq!(f.read(left), dry);
        assert_eq!(f.read(right), wet);
        assert_eq!(snapshot(&mut a, "@s")["Inventory"][0]["count"], 64);
        b.clear();
        a.action(0, right, 6);
        a.ack(6);
        destruction(&mut b, right, wet);
        published(&f, &mut b, right, WATER);
        published(&f, &mut b, left, block_state::CHEST);
        absent(&f, right);
        a.hotbar(0, ChestKind::Trapped.id());
        place(&mut a, right, 0, 7);
        published(
            &f,
            &mut b,
            right,
            state(ChestKind::Trapped, "north", "single", true),
        );
        for pos in [left, third] {
            assert_eq!(f.read(pos), block_state::CHEST);
        }
        a.action(0, right, 8);
        a.ack(8);
        look(&mut a, 45., true);
        place(&mut a, right, 0, 9);
        let single = state(ChestKind::Trapped, "east", "single", true);
        published(&f, &mut b, right, single);
        let col = f
            .store
            .load(right.chunk().x, right.chunk().z)
            .unwrap()
            .unwrap();
        assert_eq!(col.tick_requests().len(), 1);
        assert_eq!(
            col.tick_requests()[0].block_pos,
            [right.x, right.y, right.z]
        );
        assert_eq!(col.tick_requests()[0].delay, 5);
        assert_eq!(frames(&b.seen, Wire::PlayAddEntity.id(v)).count(), 0);
        live.stop();
        assert!(!f.root.join("bcore-items.dat").exists());
        let restart = f.live();
        let mut reader = Client::join_version(restart.address, "Far", 3, true, v);
        approach(&mut reader);
        assert!(open(&mut reader, right, 1, 1).iter().all(Value::is_null));
        assert_eq!(restart.state.trapped_chest_signal(right), 1);
        assert_eq!(f.read(right), single);
        restart.stop();
    }
}

#[test]
fn survival_offhand_join_and_mining_close_viewers_and_only_release_one_half() {
    for v in ProtocolVersion::ALL {
        let [right, left] = positions(v);
        let kind = ChestKind::Trapped;
        let f = Fixture::with_layout(v, |_, _| {});
        let live = f.live();
        let mut a = Client::join_version(live.address, "Builder", 1, true, v);
        let mut b = Client::join_version(live.address, "Viewer", 2, true, v);
        let mut watch = Client::join_version(live.address, "Far", 3, true, v);
        for c in [&mut a, &mut b, &mut watch] {
            approach(c);
        }
        watch.mode(3);
        a.command("give @s trapped_chest 2");
        look(&mut a, 0., false);
        place(&mut a, left, 0, 1);
        published(&f, &mut a, left, block_state::TRAPPED_CHEST);
        place(&mut a, left, 0, 2);
        assert_eq!(
            snapshot(&mut a, "@s")["Inventory"],
            json!([{"Slot":0,"id":kind.id(),"count":1}])
        );
        a.action(6, BlockPos::ZERO, 0);
        assert_eq!(snapshot(&mut a, "@s")["Inventory"][0]["Slot"], -106);
        assert!(open(&mut b, left, 1, 1).iter().all(Value::is_null));
        assert_eq!(live.state.trapped_chest_signal(left), 1);
        // On the east face, secondary use inherits the selected half's north
        // facing even though a placement on the floor would have faced east.
        look(&mut a, 90., true);
        a.clear();
        a.place(left, 5, 1, [0.9375, 0.5, 0.5], false, 3);
        a.ack(3);
        assert!(has(&a, Wire::PlaySetPlayerInventory, &[40, 0]));
        assert_eq!(snapshot(&mut a, "@s")["Inventory"], json!([]));
        wait(&mut b, Wire::PlayContainerCloseClientbound, |p| p == [1]);
        let left_id = state(kind, "north", "left", false);
        let right_id = state(kind, "north", "right", false);
        for c in [&mut a, &mut b] {
            published(&f, c, right, right_id);
            published(&f, c, left, left_id);
        }
        assert_eq!(live.state.trapped_chest_signal(left), 0);
        look(&mut a, 0., false);
        for c in [&mut a, &mut b] {
            c.move_to(11.5, 65., z(v));
            assert_eq!(snapshot(c, "@s")["Pos"], json!([11.5, 65., z(v)]));
        }
        for stack in ["bread 9", "egg 4", "stone 7"] {
            b.command(&format!("give @s {stack}"));
        }
        let bread = json!({"id":"minecraft:bread","count":9});
        let eggs = json!({"id":"minecraft:egg","count":4});
        let held = json!({"id":"minecraft:stone","count":7});
        let mut want = double(&mut b, right, 2, 2);
        assert_eq!(&want[81..84], &[bread.clone(), eggs.clone(), held.clone()]);
        for (i, slot) in [27, 0].into_iter().enumerate() {
            click(&mut b, 2, i as u8 + 1, slot, i as u8, 2);
            want.swap(slot as usize, 81 + i);
            assert_eq!(view(&mut b, 2, i as u8 + 2), want);
        }
        click(&mut b, 2, 3, 83, 0, 0);
        assert_eq!(view(&mut b, 2, 4)[90], held);
        want[83] = Value::Null;
        assert_eq!(double(&mut watch, left, 1, 1), want);
        for p in [left, right] {
            assert_eq!(live.state.trapped_chest_signal(p), 1);
        }
        a.action(0, left, 4);
        a.action(2, left, 5);
        a.ack(5);
        persisted(&f, v, kind, &want);
        assert_eq!(f.read(left), left_id);
        for c in [&mut a, &mut b, &mut watch] {
            c.clear();
        }
        a.action(0, left, 6);
        a.ack(6);
        let mut damage = packed(left).to_vec();
        damage.push(9);
        assert!(b.wait(|ps| frames(ps, CB_BLOCK_DESTRUCTION).any(|p| p.ends_with(&damage))));
        a.action(2, left, 7);
        a.action(2, left, 8);
        a.ack(8);
        for (c, window) in [(&mut b, 2), (&mut watch, 1)] {
            wait(c, Wire::PlayContainerCloseClientbound, |p| p == [window]);
            destruction(c, left, left_id);
            published(&f, c, left, block_state::AIR);
            published(&f, c, right, block_state::TRAPPED_CHEST);
        }
        for p in [left, right] {
            assert_eq!(live.state.trapped_chest_signal(p), 0);
        }
        absent(&f, left);
        let loot = [bread, json!({"id":kind.id(),"count":1})];
        for c in [&mut a, &mut b, &mut watch] {
            assert_eq!(first_stacks(c, 2), loot);
        }
        click(&mut b, 2, 4, 0, 0, 1);
        assert_eq!(
            snapshot(&mut b, "@s")["Inventory"],
            json!([{"Slot":0,"id":"minecraft:stone","count":7}])
        );
        assert_eq!(snapshot(&mut a, "@s")["Inventory"], json!([]));
        let remaining = open(&mut b, right, 3, 3);
        assert_eq!(remaining[0], eggs);
        assert!(remaining[1..27].iter().all(Value::is_null));
        assert_eq!(remaining[54], held);
        live.stop();
        drop((a, b, watch));
        let restart = f.live();
        let mut a = Client::join_version(restart.address, "Builder", 4, true, v);
        assert_eq!(first_stacks(&mut a, 2), loot);
        let restored = open(&mut a, right, 1, 1);
        assert_eq!(restored[0], eggs);
        assert!(restored[1..].iter().all(Value::is_null));
        restart.stop();
    }
}

#[test]
fn creative_unopened_loot_preserves_patches_and_leaves_the_other_table_pending() {
    for v in ProtocolVersion::ALL {
        let [right, left] = positions(v);
        let kind = ChestKind::Normal;
        let f = fixture(v, kind, "unsupported");
        let original = f.bytes();
        let old_left = f.store.load(0, left.chunk().z).unwrap().unwrap();
        let live = f.live();
        let mut a = Client::join_version(live.address, "Builder", 1, true, v);
        let mut b = Client::join_version(live.address, "Viewer", 2, true, v);
        approach(&mut a);
        a.mode(1);
        a.move_to(12., 65., z(v));
        b.mode(3);
        a.action(0, left, 1);
        a.ack(1);
        assert!(f.bytes() == original);
        assert_eq!(frames(&a.seen, Wire::PlayAddEntity.id(v)).count(), 0);
        a.action(0, right, 2);
        a.action(0, right, 3);
        a.ack(3);
        destruction(&mut b, right, state(kind, "north", "right", false));
        let want: Vec<_> = native().into_iter().filter(|v| !v.is_null()).collect();
        assert_eq!(want.len(), 12);
        for c in [&mut a, &mut b] {
            published(&f, c, right, block_state::AIR);
            published(&f, c, left, block_state::CHEST);
            assert_eq!(first_stacks(c, 12), want);
            snapshot(c, "@s");
            assert_eq!(frames(&c.seen, Wire::PlayAddEntity.id(v)).count(), 12);
        }
        absent(&f, right);
        a.hotbar(0, kind.id());
        look(&mut a, 0., false);
        place(&mut a, right, 0, 4);
        published(&f, &mut a, right, state(kind, "north", "right", false));
        assert!(saved(&f, right).slots().iter().all(Option::is_none));
        live.stop();
        let after = f.store.load(0, left.chunk().z).unwrap().unwrap();
        assert_eq!(
            old_left.pending_block_entities(),
            after.pending_block_entities()
        );
        assert_eq!(
            after.get(15, 65, left.local().2 as usize),
            Some(state(kind, "north", "left", false))
        );
    }
}
