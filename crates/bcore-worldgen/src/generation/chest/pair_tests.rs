use super::*;
use sha2::{Digest, Sha256};

const LEFT: BlockPos = BlockPos::new(-17, 65, 32);
const RIGHT: BlockPos = BlockPos::new(-16, 65, 32);

fn capture() -> Value {
    let bytes = include_bytes!("../../../tests/data/double_chest_26_3.json");
    assert_eq!(
        format!("{:x}", Sha256::digest(bytes)),
        "2754fe89cfdffa97fed06bbeeab2371a71b57def20f2ba5f824c1b58da9bc131"
    );
    let data: Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!(data["schema"], "bcore.double-chest.v1");
    assert_eq!(data["repeat_matches"], true);
    assert_eq!(
        data["26.2"]["jar_sha256"],
        bcore_registry::SERVER_JAR_SHA256
    );
    assert_eq!(
        data["26.3"]["jar_sha256"],
        bcore_registry::SERVER_JAR_SHA256_26_3
    );
    data
}

fn state(name: &str, facing: &str, kind: &str, waterlogged: bool) -> u32 {
    StructureAssets::bundled()
        .blocks
        .parse_state(&format!(
            "minecraft:{name}[facing={facing},type={kind},waterlogged={waterlogged}]"
        ))
        .unwrap()
}

#[test]
fn typed_factory_save_and_reload_keep_distinct_block_entity_ids() {
    let data = capture();
    let blocks = &StructureAssets::bundled().blocks;
    for kind in [ChestKind::Normal, ChestKind::Trapped] {
        let name = kind.id().strip_prefix("minecraft:").unwrap();
        let expected = &data["rules"][format!("{}_factory", name.to_uppercase())];
        let factory = &blocks.block_entities[kind.id()];
        assert_eq!(expected["id"], factory.type_id);
        assert_eq!(expected["randomizable"], factory.randomizable);
        let pos = (LEFT.x, LEFT.y, LEFT.z);
        let id = blocks.default_state(name).unwrap();
        for key in ["empty", "saved"] {
            let tag: Nbt = serde_json::from_value(expected[key].clone()).unwrap();
            let pending = if key == "empty" {
                PendingBlockEntity::dummy(pos)
            } else {
                PendingBlockEntity::from_nbt(&tag)
            };
            let MaterializedBlockEntity::Feature(entity) = pending.materialize(id, pos).unwrap()
            else {
                panic!("missing chest")
            };
            assert_eq!(entity.full_nbt().unwrap(), tag);
            assert_eq!(entity.type_id, factory.type_id);
            assert_eq!(
                entity.update_nbt().unwrap(),
                serde_json::from_value(expected["update"].clone()).unwrap()
            );
            let other = if kind == ChestKind::Normal {
                ChestKind::Trapped
            } else {
                ChestKind::Normal
            };
            let wrong_id = blocks.default_state(other.id()).unwrap();
            assert!(PendingBlockEntity::from_nbt(&tag)
                .materialize(wrong_id, pos)
                .is_err());
            assert!(
                ChestInventory::from_nbt_for(LootEngine::vanilla().unwrap(), &tag, other).is_err()
            );
        }
    }
}

#[test]
fn all_native_combinations_check_partner_order_obstruction_and_missing_entities() {
    let data = capture();
    let rows = data["rules"]["combinations"].as_array().unwrap();
    let mut checked = 0;
    for row in rows {
        let [name, facing, kind] = [0, 1, 2].map(|i| row[i].as_str().unwrap().to_lowercase());
        let [x, y, z]: [i32; 3] = serde_json::from_value(row[3].clone()).unwrap();
        let other = BlockPos::new(x, y, z);
        let id = state(&name, &facing, &kind, false);
        assert_eq!(
            ChestLayout::resolve(LEFT, |pos| (pos == LEFT).then_some(id), |_| true, |_| false),
            None
        );
        let opposite = if kind == "left" { "right" } else { "left" };
        let mixed = if name == "chest" {
            "trapped_chest"
        } else {
            "chest"
        };
        let rotated = if facing == "east" { "south" } else { "east" };
        for (test, expected) in row[4].as_object().unwrap() {
            let partner = match test.as_str() {
                "air" => bcore_registry::block_state::AIR,
                "mixed" | "blocked_mixed" => state(mixed, &facing, opposite, false),
                "rotated" => state(&name, rotated, opposite, false),
                "single" => state(&name, &facing, "single", false),
                "same" => id,
                _ => state(&name, &facing, opposite, test == "waterlogged"),
            };
            let block = |p| {
                if p == LEFT {
                    Some(id)
                } else {
                    assert_eq!(p, other);
                    Some(partner)
                }
            };
            let exists = |p| {
                if p == LEFT {
                    test != "missing"
                } else {
                    !test.ends_with("missing_partner")
                }
            };
            for ignore in [false, true] {
                let blocked = |p| {
                    !ignore
                        && if p == LEFT {
                            test == "blocked"
                        } else {
                            test.starts_with("blocked_")
                        }
                };
                let layout = ChestLayout::resolve(LEFT, block, exists, blocked);
                let result = layout.map_or(0, |layout| {
                    assert_eq!(layout.kind().id(), format!("minecraft:{name}"));
                    if layout.second().is_some() {
                        assert_eq!(
                            ChestLayout::resolve(other, block, exists, blocked),
                            Some(layout)
                        );
                    }
                    if layout.first() == LEFT {
                        layout.slot_count() as i32
                    } else {
                        -54
                    }
                });
                assert_eq!(
                    expected[ignore as usize], result,
                    "{name} {kind} {facing} {test}"
                );
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 416);
}

pub(super) fn pair(
    positions: [BlockPos; 2],
    name: &str,
    table: &str,
    seed: i64,
) -> GenerationWorld {
    let world = GenerationWorld::new_26_3(42);
    let mut s = world.state.lock().unwrap();
    for (i, pos) in positions.into_iter().enumerate() {
        let key = pos.chunk();
        let mut holder = ChunkHolder::new(key);
        for status in ChunkStatus::ALL.into_iter().take(ChunkStatus::Full.index()) {
            holder.progress.stages[status.index()].state = StageState::Complete;
            holder.progress.stages[status.index()].attempts = 1;
        }
        s.holders.insert((key.x, key.z), holder);
        let chunk = s.region.owned_chunk_mut(key);
        let (x, y, z) = local(pos);
        chunk.set(x, y, z, state(name, "north", ["right", "left"][i], i == 0));
        let mut tag = if i == 0 {
            deferred("minecraft:chests/ancient_city", -7254086727650229488)
        } else {
            deferred(table, seed)
        };
        let fields = tag.compound_mut().unwrap();
        fields.insert("id".into(), Nbt::String(format!("minecraft:{name}")));
        for (key, val) in [("x", pos.x), ("y", pos.y), ("z", pos.z)] {
            fields.insert(key.into(), Nbt::Int(val));
        }
        assert!(chunk.set_pending_block_entity(x, y, z, PendingBlockEntity::from_nbt(&tag)));
    }
    for key in positions
        .map(BlockPos::chunk)
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>()
    {
        s.run_stage(world.generator, key, ChunkStatus::Full)
            .unwrap();
    }
    drop(s);
    world
}

fn reject(_: &[ChunkPos]) {
    panic!("unexpected write")
}

fn flatten(inventories: Vec<ChestInventory>) -> Vec<Option<ItemStack>> {
    inventories
        .into_iter()
        .flat_map(ChestInventory::into_slots)
        .collect()
}

#[test]
fn second_table_preflight_and_spectator_leave_both_pending_tags_untouched() {
    for (key, seed, spectator) in [
        ("minecraft:chests/simple_dungeon", 0, false),
        ("minecraft:chests/shipwreck_map", 4, false),
        ("minecraft:chests/abandoned_mineshaft", 4, false),
        ("minecraft:chests/abandoned_camp_secret_chest", 4, false),
        ("minecraft:chests/simple_dungeon", 42, true),
    ] {
        let world = pair([RIGHT, LEFT], "chest", key, seed);
        let mut batch = world.level_access().unwrap();
        let layout = batch.chest_layout(LEFT, |_| false).unwrap();
        let before = [RIGHT, LEFT].map(|p| batch.snapshot(p.chunk()).unwrap());
        assert!(batch
            .open_chest_menu(layout, spectator, |_| true, reject)
            .unwrap()
            .is_none());
        assert!(batch
            .open_chest(LEFT, false, || panic!("partial open"))
            .unwrap()
            .is_none());
        for (pos, snapshot) in [RIGHT, LEFT].into_iter().zip(before) {
            assert_eq!(batch.snapshot(pos.chunk()).unwrap(), snapshot);
        }
    }
}

#[test]
fn atomic_pair_rejects_stale_and_invalid_second_half_before_either_write() {
    for name in ["chest", "trapped_chest"] {
        for positions in [[RIGHT, LEFT], [MENU_POS, BlockPos::new(7, 80, 8)]] {
            let world = pair(positions, name, "minecraft:chests/simple_dungeon", 42);
            let mut batch = world.level_access().unwrap();
            let layout = batch.chest_layout(positions[1], |_| false).unwrap();
            assert_eq!(layout.positions().collect::<Vec<_>>(), positions);
            let mut chunks = positions.map(BlockPos::chunk).to_vec();
            chunks.dedup();
            let mut writes = Vec::new();
            let halves = batch
                .open_chest_menu(
                    layout,
                    false,
                    |_| true,
                    |keys| writes.extend_from_slice(keys),
                )
                .unwrap()
                .unwrap();
            assert_eq!(writes, chunks);
            assert_eq!(halves[0].loot_seed(), -7254086727650229488);
            assert_eq!(halves[1].loot_seed(), 42);
            let slots = flatten(halves);
            assert_eq!(slots.len(), 54);
            assert_eq!(slots[3].as_ref().unwrap().id(), "minecraft:iron_leggings");
            let before = positions.map(|p| batch.snapshot(p.chunk()).unwrap());
            let mut swapped = slots.clone();
            swapped.swap(3, 53);
            let mut stale = slots.clone();
            stale[53] = slots[3].clone();
            let mut invalid = swapped.clone();
            invalid[53] = Some(swapped[53].as_ref().unwrap().with_count(2));
            assert!(!batch
                .replace_chest_menu(layout, &stale, &swapped, reject)
                .unwrap());
            assert!(!batch
                .replace_chest_menu(layout, &slots, &invalid, reject)
                .unwrap());
            assert!(!batch
                .replace_chest_menu(layout, &slots, &swapped[..27], reject)
                .unwrap());
            assert!(!batch
                .replace_chest_menu(layout, &slots, &slots, reject)
                .unwrap());
            for (p, snapshot) in positions.into_iter().zip(before) {
                assert_eq!(batch.snapshot(p.chunk()).unwrap(), snapshot);
            }
            writes.clear();
            assert!(batch
                .replace_chest_menu(layout, &slots, &swapped, |keys| writes
                    .extend_from_slice(keys))
                .unwrap());
            assert_eq!(writes, chunks);
            let reopened = batch
                .open_chest_menu(layout, true, |_| true, reject)
                .unwrap()
                .unwrap();
            assert_eq!(reopened[0].loot_seed(), -7254086727650229488);
            assert_eq!(reopened[1].loot_seed(), 42);
            assert_eq!(flatten(reopened), swapped);
            let mut second_only = swapped.clone();
            second_only[53] = None;
            writes.clear();
            assert!(batch
                .replace_chest_menu(layout, &swapped, &second_only, |keys| writes
                    .extend_from_slice(keys))
                .unwrap());
            assert_eq!(writes, [positions[1].chunk()]);
            assert!(!batch
                .replace_chest_menu(layout, &swapped, &slots, reject)
                .unwrap());
            for p in positions {
                let snapshot = batch.snapshot(p.chunk()).unwrap();
                let tag = snapshot.feature_block_entities()[&local(p)]
                    .full_nbt()
                    .unwrap();
                assert_eq!(
                    tag.get("id").and_then(Nbt::string),
                    Some(layout.kind().id())
                );
                assert!(tag.get("LootTable").is_none() && tag.get("LootTableSeed").is_none());
            }
        }
    }
}
