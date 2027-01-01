//! Opposite halves of one container, placed on either side of a column boundary.
use super::*;
use bcore_worldgen::block_entity::ChestKind;
use bcore_worldgen::block_predicate::Direction;
use bcore_worldgen::structure::template_pool::StructureAssets;

#[path = "chest_edit.rs"]
mod edit;

const DUNGEON: &str = "minecraft:chests/simple_dungeon";

fn positions(v: ProtocolVersion) -> [BlockPos; 2] {
    let z = if v == ProtocolVersion::V26_2 { -7 } else { 6 };
    [16, 15].map(|x| BlockPos::new(x, 65, z))
}

fn fixture(v: ProtocolVersion, kind: ChestKind, variant: &str) -> Fixture {
    let states = &StructureAssets::bundled().blocks;
    Fixture::with_layout(v, |key, column| {
        for (n, pos) in positions(v).into_iter().enumerate() {
            if key != (pos.chunk().x, pos.chunk().z) {
                continue;
            }
            let (x, y, z) = pos.local();
            let (x, z) = (x as usize, z as usize);
            let block = if n == 1 && variant == "mixed" {
                ChestKind::Trapped
            } else {
                kind
            };
            let mut state = states.default_state(block.id()).unwrap();
            if variant != "single" {
                state = states
                    .with_property(state, "type", ["right", "left"][n])
                    .unwrap();
            }
            if n == 1 && variant == "wet" {
                state = states.with_property(state, "waterlogged", "true").unwrap();
            }
            assert!(column.set(x, y, z, state));
            if variant == ["block_right", "block_left"][n] {
                assert!(column.set(x, y + 1, z, STONE));
            }
            let table = if n == 0 {
                TABLE
            } else if variant == "unsupported" {
                "minecraft:chests/shipwreck_map"
            } else {
                DUNGEON
            };
            let seed = if n == 0 {
                SEED
            } else if variant == "zero" {
                0
            } else {
                42
            };
            let tag = Nbt::Compound(
                [
                    ("id".into(), Nbt::String(block.id().into())),
                    ("x".into(), Nbt::Int(pos.x)),
                    ("y".into(), Nbt::Int(y)),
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
        }
    })
}

fn approach(c: &mut Client) {
    at_chest(c, positions(c.version)[1]);
    c.move_to(14.5, 65., z(c.version));
    assert_eq!(snapshot(c, "@s")["Pos"], json!([14.5, 65., z(c.version)]));
    c.clear();
}

fn expected() -> Vec<Value> {
    let mut result = native();
    result.resize(91, Value::Null);
    let data: Value = serde_json::from_str(include_str!(
        "../../../bcore-worldgen/tests/data/chest_loot_26_3.json"
    ))
    .unwrap();
    for (slot, stack) in data["fills"][DUNGEON]["42"].as_object().unwrap() {
        result[27 + slot.parse::<usize>().unwrap()] = stack.clone();
    }
    result
}

fn persisted(f: &Fixture, v: ProtocolVersion, kind: ChestKind, expected: &[Value]) {
    for (i, p) in positions(v).into_iter().enumerate() {
        let column = f.store.load(p.chunk().x, p.chunk().z).unwrap().unwrap();
        let (x, y, z) = p.local();
        let local = (x as usize, y, z as usize);
        assert!(!column.pending_block_entities().contains_key(&local));
        let entity = &column.feature_block_entities()[&local];
        assert_eq!(entity.full_data["id"], kind.id());
        let tag = entity.full_nbt().unwrap();
        assert!(tag.get("LootTable").is_none() && tag.get("LootTableSeed").is_none());
        let inventory = ChestInventory::from_nbt_for(
            LootEngine::vanilla_for(f.store.version().worldgen()).unwrap(),
            &tag,
            kind,
        )
        .unwrap();
        for (n, stack) in inventory.slots().iter().enumerate() {
            assert_eq!(
                stack.as_ref().map_or(Value::Null, |s| s.to_json()),
                expected[i * 27 + n],
                "{p:?} {n}"
            );
        }
    }
}

fn view(c: &mut Client, window: u8, state: u8) -> Vec<Value> {
    read_contents(c, window, state, 90)
}

fn double(c: &mut Client, p: BlockPos, seq: i32, window: u8) -> Vec<Value> {
    use_chest(c, p, seq);
    wait(c, Wire::PlayOpenScreen, |data| {
        data.starts_with(&[window, 5, 10]) && text_contains(data, "container.chestDouble")
    });
    view(c, window, 1)
}

fn events(c: &mut Client, kind: ChestKind, count: u8, audible: bool) {
    let v = c.version;
    let [right, left] = positions(v);
    let id = match (kind, v) {
        (ChestKind::Normal, ProtocolVersion::V26_2) => 201,
        (ChestKind::Normal, ProtocolVersion::V26_3) => 245,
        (ChestKind::Trapped, ProtocolVersion::V26_2) => 470,
        (ChestKind::Trapped, ProtocolVersion::V26_3) => 523,
    };
    let lid = |p| {
        let mut packet = packed(p).to_vec();
        packet.extend([1, count]);
        encode_varint(id, &mut packet);
        packet
    };
    wait(c, Wire::PlayBlockEvent, |p| p == lid(left));
    let lids: Vec<_> = frames(&c.seen, Wire::PlayBlockEvent.id(v)).collect();
    assert_eq!(lids, [lid(right), lid(left)]);
    let sounds: Vec<_> = frames(&c.seen, Wire::PlaySound.id(v)).collect();
    assert_eq!(sounds.len(), usize::from(audible));
    if audible {
        let mut prefix = vec![];
        encode_varint(if count == 0 { 348 } else { 350 }, &mut prefix);
        prefix.push(4);
        for coordinate in [128, 524, left.z * 8 + 4] {
            prefix.extend(coordinate.to_be_bytes());
        }
        prefix.extend(0.5f32.to_be_bytes());
        assert!(sounds[0].starts_with(&prefix));
    }
    c.clear();
}

#[test]
fn opposite_halves_cursor_offhand_drag_and_restart_commit_two_distinct_columns() {
    for v in ProtocolVersion::ALL {
        let kind = ChestKind::Normal;
        let f = fixture(v, kind, "wet");
        let original = f.bytes();
        let s = f.live();
        let [right, left] = positions(v);
        let mut a = Client::join_version(s.address, "Builder", 1, true, v);
        let mut b = Client::join_version(s.address, "Viewer", 2, true, v);
        approach(&mut a);
        approach(&mut b);
        let mut want = expected();
        assert_eq!(double(&mut a, left, 1, 1), want);
        events(&mut a, kind, 1, true);
        events(&mut b, kind, 1, true);
        persisted(&f, v, kind, &want);
        assert_eq!(double(&mut b, right, 1, 1), want);
        events(&mut a, kind, 2, false);
        events(&mut b, kind, 2, false);
        click(&mut a, 1, 1, 3, 0, 1);
        let leggings = want[3].take();
        assert_eq!(view(&mut a, 1, 2)[89], leggings);
        assert_eq!(view(&mut b, 1, 2), want);
        click(&mut a, 1, 2, 89, 40, 2);
        assert_eq!(view(&mut a, 1, 3), want);
        assert_eq!(snapshot(&mut a, "@s")["Inventory"][0]["Slot"], -106);
        click(&mut a, 1, 3, 27, 40, 2);
        want[27] = leggings;
        assert_eq!(view(&mut a, 1, 4), want);
        assert_eq!(view(&mut b, 1, 3), want);
        for (window, state, slot) in [(1, 2, 27), (0, 3, 27), (1, 3, 90), (2, 3, 27)] {
            click(&mut b, window, state, slot, 0, 1);
            assert_eq!(view(&mut b, 1, 3), want);
        }
        click(&mut b, 1, 3, 2, 0, 0);
        let mut torches = want[2].take();
        assert_eq!(view(&mut b, 1, 4)[90], torches);
        assert_eq!(view(&mut a, 1, 5), want);
        b.clear();
        for (slot, button) in [(-999i16, 0), (26, 1), (28, 1), (-999, 2)] {
            let [hi, lo] = slot.to_be_bytes();
            b.send(SB_CONTAINER_CLICK, &[1, 4, hi, lo, button, 5, 0, 0]);
        }
        torches["count"] = json!(5);
        want[26] = torches.clone();
        want[28] = torches;
        assert_eq!(view(&mut b, 1, 5), want);
        assert_eq!(view(&mut a, 1, 6), want);
        a.clear();
        b.clear();
        a.send(SB_CONTAINER_CLOSE, &[1]);
        events(&mut b, kind, 1, false);
        b.send(SB_CONTAINER_CLOSE, &[1]);
        events(&mut b, kind, 0, true);
        assert_eq!(double(&mut a, right, 2, 2), want);
        click(&mut a, 1, 1, 27, 0, 1);
        assert_eq!(view(&mut a, 2, 1), want);
        drop((a, b));
        s.stop();
        persisted(&f, v, kind, &want);
        let changed: Vec<_> = f
            .bytes()
            .iter()
            .zip(&original)
            .enumerate()
            .filter_map(|(i, (a, b))| (a != b).then_some(f.originals[i].0))
            .collect();
        assert_eq!(changed.len(), 2);
        for pos in [right, left] {
            assert!(changed.contains(&(pos.chunk().x, pos.chunk().z)));
        }
        let written = f.bytes();
        let s = f.live();
        let mut c = Client::join_version(s.address, "Far", 3, true, v);
        approach(&mut c);
        assert_eq!(double(&mut c, left, 1, 1), want);
        drop(c);
        s.stop();
        assert!(written == f.bytes());
    }
}

#[test]
fn last_slot_race_has_one_winner_and_spectator_never_powers_either_half() {
    for v in ProtocolVersion::ALL {
        let kind = ChestKind::Trapped;
        let f = fixture(v, kind, "paired");
        let s = f.live();
        let [right, left] = positions(v);
        let signal = |n| {
            for p in [right, left] {
                assert_eq!(s.state.trapped_chest_signal(p), n);
                assert_eq!(s.state.trapped_chest_direct_signal(p, Direction::Up), n);
                assert_eq!(s.state.trapped_chest_direct_signal(p, Direction::Down), 0);
            }
        };
        let mut a = Client::join_version(s.address, "Builder", 1, true, v);
        let mut b = Client::join_version(s.address, "Viewer", 2, true, v);
        let mut watch = Client::join_version(s.address, "Far", 3, true, v);
        for c in [&mut a, &mut b, &mut watch] {
            approach(c);
        }
        watch.mode(3);
        let original = f.bytes();
        use_chest(&mut watch, left, 1);
        assert!(frames(&watch.seen, Wire::PlayOpenScreen.id(v))
            .next()
            .is_none());
        signal(0);
        assert!(f.bytes() == original);
        let mut want = expected();
        assert_eq!(double(&mut a, right, 1, 1), want);
        events(&mut watch, kind, 1, true);
        signal(1);
        assert_eq!(double(&mut watch, left, 2, 1), want);
        assert_eq!(frames(&watch.seen, Wire::PlayBlockEvent.id(v)).count(), 0);
        click(&mut watch, 1, 1, 53, 0, 1);
        assert_eq!(view(&mut watch, 1, 1), want);
        signal(1);
        assert_eq!(double(&mut b, left, 1, 1), want);
        events(&mut watch, kind, 2, false);
        signal(2);
        click(&mut a, 1, 1, 53, 0, 1);
        click(&mut b, 1, 1, 53, 0, 1);
        let got_a = view(&mut a, 1, 2);
        let got_b = view(&mut b, 1, 2);
        let flesh = want[53].take();
        assert_eq!(flesh["id"], "minecraft:rotten_flesh");
        assert_eq!(view(&mut watch, 1, 2), want);
        let (got, other) = if got_a[89].is_null() {
            (got_b, got_a)
        } else {
            (got_a, got_b)
        };
        assert_eq!(other, want);
        assert_eq!(got[89], flesh);
        assert!(got[53].is_null());
        watch.clear();
        drop(a);
        events(&mut watch, kind, 1, false);
        signal(1);
        b.move_to(7.4, 65., z(v));
        wait(&mut b, Wire::PlayContainerCloseClientbound, |data| {
            data == [1]
        });
        events(&mut watch, kind, 0, true);
        signal(0);
        click(&mut watch, 1, 2, 3, 0, 0);
        assert_eq!(view(&mut watch, 1, 2), want);
        drop((b, watch));
        s.stop();
        persisted(&f, v, kind, &want);
    }
}

#[test]
fn second_half_unsupported_or_obstructed_preserves_every_pending_key() {
    for v in ProtocolVersion::ALL {
        for variant in ["unsupported", "zero", "block_right", "block_left"] {
            let f = fixture(v, ChestKind::Normal, variant);
            let original = f.bytes();
            let s = f.live();
            let mut a = Client::join_version(s.address, "Builder", 1, true, v);
            approach(&mut a);
            for (i, pos) in positions(v).into_iter().enumerate() {
                use_chest(&mut a, pos, i as i32 + 1);
                for wire in [Wire::PlayOpenScreen, Wire::PlayBlockEvent, Wire::PlaySound] {
                    assert!(
                        frames(&a.seen, wire.id(v)).next().is_none(),
                        "{variant} {pos:?} {wire:?}"
                    );
                }
            }
            drop(a);
            s.stop();
            assert!(f.bytes() == original, "{v:?} {variant}");
        }
    }
}

#[test]
fn trapped_singles_and_mixed_neighbors_keep_independent_windows_and_power() {
    for v in ProtocolVersion::ALL {
        for (kind, variant) in [(ChestKind::Trapped, "single"), (ChestKind::Normal, "mixed")] {
            let f = fixture(v, kind, variant);
            let s = f.live();
            let [right, left] = positions(v);
            let mut a = Client::join_version(s.address, "Builder", 1, true, v);
            let mut b = Client::join_version(s.address, "Viewer", 2, true, v);
            approach(&mut a);
            approach(&mut b);
            assert_eq!(open(&mut a, right, 1, 1), native());
            let first = u8::from(kind == ChestKind::Trapped);
            assert_eq!(s.state.trapped_chest_signal(right), first);
            assert_eq!(s.state.trapped_chest_signal(left), 0);
            let slots = open(&mut b, left, 1, 1);
            assert_eq!(&slots[..27], &expected()[27..54]);
            assert_eq!(s.state.trapped_chest_signal(right), first);
            assert_eq!(s.state.trapped_chest_signal(left), 1);
            a.clear();
            click(&mut b, 1, 1, 26, 0, 1);
            assert_eq!(contents(&mut b, 1, 2)[62], slots[26]);
            snapshot(&mut a, "@s");
            assert_eq!(
                frames(&a.seen, Wire::PlayContainerSetContent.id(v)).count(),
                0
            );
            let state = s.state.clone();
            s.stop();
            for p in [left, right] {
                assert_eq!(state.trapped_chest_signal(p), 0);
            }
        }
    }
}

#[test]
fn cursor_disconnect_and_death_cannot_duplicate_a_transfer_between_halves() {
    for v in ProtocolVersion::ALL {
        let kind = ChestKind::Trapped;
        let f = fixture(v, kind, "paired");
        let [right, left] = positions(v);
        let s = f.live();
        let mut a = Client::join_version(s.address, "Builder", 1, true, v);
        let mut peer = Client::join_version(s.address, "Viewer", 2, true, v);
        approach(&mut a);
        approach(&mut peer);
        let mut want = double(&mut a, left, 1, 1);
        let leggings = want[3].take();
        click(&mut a, 1, 1, 3, 0, 0);
        assert_eq!(view(&mut a, 1, 2)[90], leggings);
        events(&mut peer, kind, 1, true);
        drop(a);
        events(&mut peer, kind, 0, true);
        let mut a = Client::join_version(s.address, "Builder", 4, true, v);
        assert_eq!(contents(&mut a, 0, 1)[36], leggings);
        let opened = double(&mut a, right, 1, 1);
        assert!(opened[3].is_null());
        assert_eq!(opened[81], leggings);
        click(&mut a, 1, 1, 27, 0, 2);
        want[27] = leggings.clone();
        assert_eq!(view(&mut a, 1, 2), want);
        click(&mut a, 1, 2, 27, 0, 0);
        assert_eq!(view(&mut a, 1, 3)[90], leggings);
        want[27] = Value::Null;
        events(&mut peer, kind, 1, true);
        a.command("kill");
        wait(&mut a, Wire::PlayPlayerCombatKill, |_| true);
        events(&mut peer, kind, 0, true);
        for p in [right, left] {
            assert_eq!(s.state.trapped_chest_signal(p), 0);
        }
        assert_eq!(snapshot(&mut a, "@s")["Inventory"], json!([]));
        assert_eq!(double(&mut peer, left, 1, 1), want);
        s.stop();
        persisted(&f, v, kind, &want);
    }
}
