use super::*;
use crate::block_predicate::Direction;
use crate::generation::chest::state::ChestState;
use crate::generation::ReturnedChunk;
use bcore_registry::block_state::{AIR, CHEST, STONE, WATER};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

const LEFT: BlockPos = BlockPos::new(-17, 65, 32);
const RIGHT: BlockPos = BlockPos::new(-16, 65, 32);

fn capture() -> &'static Value {
    static DATA: OnceLock<Value> = OnceLock::new();
    DATA.get_or_init(|| {
        let bytes = include_bytes!("../../../tests/data/chest_edit_26_3.json");
        assert_eq!(
            format!("{:x}", Sha256::digest(bytes)),
            "1518571507b1a1660d236473838f04272a9fea85f817f08b469fbe85a4b7ef02"
        );
        let data: Value = serde_json::from_slice(bytes).unwrap();
        assert_eq!(data["schema"], "bcore.chest-edit.v1");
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
    })
}

fn ids() -> Vec<u32> {
    serde_json::from_value(capture()["26.2"]["ids"].clone()).unwrap()
}

fn place(kind: ChestKind) -> ChestEdit {
    ChestEdit::Place(ChestPlacement {
        kind,
        yaw: 0.,
        face: Direction::Up,
        secondary: false,
    })
}

#[test]
fn native_placement_includes_yaw_ties_secondary_face_water_and_two_candidates() {
    let ids = ids();
    let data = capture();
    assert_eq!(ids.len(), 53);
    for (i, &id) in ids.iter().enumerate() {
        assert_eq!(
            data["26.3"]["ids"][i],
            bcore_registry::remap_worldgen_state_to_26_3(id).unwrap()
        );
        if let Some(state) = ChestState::read(id) {
            assert_eq!(state.id(), id);
            let info = &data["rules"]["states"][i - 5];
            assert_eq!(info[4], 2.5);
            assert_eq!(info[5], false);
            assert_eq!(state.replacement(), ids[info[6].as_u64().unwrap() as usize]);
        }
    }
    let rows = data["rules"]["placements"].as_array().unwrap();
    assert_eq!(rows.len(), 1512);
    let mut pairs = 0;
    for row in rows {
        let request = ChestPlacement {
            kind: if row[0] == 0 {
                ChestKind::Normal
            } else {
                ChestKind::Trapped
            },
            yaw: row[1].as_f64().unwrap() as f32,
            face: Direction::ALL[row[2].as_u64().unwrap() as usize],
            secondary: row[3].as_bool().unwrap(),
        };
        let target = ids[row[4].as_u64().unwrap() as usize];
        let state = request
            .resolve(target, |dir| {
                let n = Direction::HORIZONTAL
                    .iter()
                    .position(|d| *d == dir)
                    .unwrap();
                Some(ids[row[5][n].as_u64().unwrap() as usize])
            })
            .unwrap();
        assert_eq!(state.id(), ids[row[6].as_u64().unwrap() as usize], "{row}");
        pairs += usize::from(state.partner.is_some());
    }
    assert_eq!(pairs, 528);
}

#[test]
fn all_native_shape_updates_match_without_connecting_a_third_block() {
    let ids = ids();
    let data = &capture()["rules"];
    assert_eq!(
        data["update_order"],
        json!(edit::UPDATE_ORDER.map(|d| d as u8))
    );
    let mut changes = 0;
    for (i, &id) in ids[5..].iter().enumerate() {
        let state = ChestState::read(id).unwrap();
        for face in Direction::ALL {
            let row = &data["updates"][i][face as usize];
            for (j, &neighbor) in ids.iter().enumerate() {
                let after = state.updated(face, ChestState::read(neighbor));
                assert_eq!(
                    after.id(),
                    ids[row[j].as_u64().unwrap() as usize],
                    "{state:?} {face:?} {neighbor}"
                );
                changes += usize::from(after != state);
                assert_eq!(after.wet, state.wet);
            }
        }
    }
    assert_eq!(changes, 992);
}

fn bread(version: WorldgenVersion, count: i32) -> Option<ItemStack> {
    Some(
        LootEngine::vanilla_for(version)
            .unwrap()
            .item_stack("minecraft:bread", count)
            .unwrap(),
    )
}

fn set_count(world: &GenerationWorld, count: i32) {
    let mut access = world.level_access().unwrap();
    let layout = access.chest_layout(MENU_POS, |_| false).unwrap();
    let contents = access
        .open_chest_menu(layout, false, |_| true, |_| {})
        .unwrap()
        .unwrap();
    let old = contents[0].slots();
    let mut new = old.clone();
    new[0] = bread(world.version(), count);
    assert!(access
        .replace_chest_menu(layout, old, &new, |_| {})
        .unwrap());
}

fn observe(old: &ReturnedChunk, live: &ReturnedChunk, kind: ChestKind, row: &Value) {
    let ids = ids();
    for (i, handle) in [old, live].into_iter().enumerate() {
        let saved = handle.prepare_save(0).unwrap();
        let state = saved.view.chunk.get(LOCAL.0, LOCAL.1, LOCAL.2).unwrap();
        assert_eq!(state, ids[row[i].as_u64().unwrap() as usize]);
        let count = saved.block_entity_tags.get(&LOCAL).map_or(-1, |nbt| {
            let inv =
                ChestInventory::from_nbt_for(LootEngine::vanilla().unwrap(), nbt, kind).unwrap();
            inv.slots()[0].as_ref().map_or(0, ItemStack::count)
        });
        assert_eq!(row[i + 4], count);
        if i == 0 {
            assert_eq!(
                row[2],
                saved.view.chunk.feature_block_entities.contains_key(&LOCAL)
            );
            assert_eq!(
                row[2],
                !saved.view.chunk.pending_block_entities.contains_key(&LOCAL)
            );
        }
    }
}

#[test]
fn removal_detaches_emptied_live_members_but_preserves_the_original_proto_tag() {
    for case in capture()["rules"]["retained"].as_array().unwrap() {
        let kind = if case[0] == "CHEST" {
            ChestKind::Normal
        } else {
            ChestKind::Trapped
        };
        let mut slots = ChestSlots::default();
        slots[0] = bread(WorldgenVersion::V26_2, 13);
        let inv =
            ChestInventory::with_slots(LootEngine::vanilla().unwrap(), slots, None, 0).unwrap();
        let mut tag = deferred("minecraft:chests/simple_dungeon", 42);
        tag.compound_mut()
            .unwrap()
            .insert("id".into(), Nbt::String(kind.id().into()));
        inv.write_nbt_for(&mut tag, kind).unwrap();
        for g in [GenerationWorld::new(42), GenerationWorld::new_26_3(42)] {
            let world = chest_world(g, &tag, case[1].as_bool().unwrap(), kind);
            let old = world
                .returned_chunk(POS, ChunkStatus::Light)
                .unwrap()
                .unwrap();
            convert(&world);
            let live = world
                .returned_chunk(POS, ChunkStatus::Full)
                .unwrap()
                .unwrap();
            let rows = &case[2];
            observe(&old, &live, kind, &rows[0]);
            set_count(&world, 7);
            observe(&old, &live, kind, &rows[1]);
            let id = StructureAssets::bundled()
                .blocks
                .default_state(kind.id())
                .unwrap();
            let (_, payout) = world
                .level_access()
                .unwrap()
                .edit_chest(MENU_POS, id, ChestEdit::Break, 0, |_, slots| slots.cloned())
                .unwrap()
                .unwrap();
            assert_eq!(payout[0], bread(world.version(), 7));
            observe(&old, &live, kind, &rows[2]);
            world
                .level_access()
                .unwrap()
                .edit_chest(MENU_POS, AIR, place(kind), 1, |_, slots| {
                    slots.is_none().then_some(())
                })
                .unwrap()
                .unwrap();
            set_count(&world, 3);
            observe(&old, &live, kind, &rows[3]);
        }
    }
}

#[test]
fn removing_a_generated_dungeon_chest_drops_its_loot_once_and_detaches_its_inventory() {
    let world = world(&deferred("minecraft:chests/simple_dungeon", 42), false);
    assert!(world
        .state
        .lock()
        .unwrap()
        .region
        .owned_chunk_mut(POS)
        .set_block_entity(8, 80, 8, BlockEntity::DungeonChest { loot_seed: 42 }));
    let old = world
        .returned_chunk(POS, ChunkStatus::Light)
        .unwrap()
        .unwrap();
    convert(&world);
    let mut access = world.level_access().unwrap();
    let (_, payout) = access
        .edit_chest(MENU_POS, CHEST, ChestEdit::Break, 0, |_, slots| {
            slots.cloned()
        })
        .unwrap()
        .unwrap();
    let expected = LootEngine::vanilla()
        .unwrap()
        .fill_chest("minecraft:chests/simple_dungeon", 42)
        .unwrap();
    assert_eq!(&payout[..], &expected[..]);
    assert!(access
        .edit_chest(MENU_POS, CHEST, ChestEdit::Break, 0, |_, _| Some(()))
        .unwrap()
        .is_none());
    drop(access);
    let nbt = &old.prepare_save(0).unwrap().block_entity_tags[&LOCAL];
    assert!(nbt.get("LootTable").is_none());
    assert!(nbt.get("Items").unwrap().list().unwrap().is_empty());
    assert!(world
        .prepare_chunk_save(POS, 0)
        .unwrap()
        .block_entity_tags
        .is_empty());
}

#[test]
fn breaking_a_half_fills_only_its_table_and_rejoining_preserves_the_other_tag_and_water() {
    for name in ["chest", "trapped_chest"] {
        let world = pair::pair([RIGHT, LEFT], name, "minecraft:chests/shipwreck_map", 4);
        let mut access = world.level_access().unwrap();
        let id = access.block(RIGHT).unwrap();
        let kind = ChestKind::from_state(id).unwrap();
        let original = [LEFT, RIGHT].map(|p| access.snapshot(p.chunk()).unwrap());
        let partner_tag = &original[0].pending_block_entities()[&local(LEFT)];
        let unsupported = access.block(LEFT).unwrap();
        assert!(access
            .edit_chest(LEFT, unsupported, ChestEdit::Break, 100, |_, _| Some(()))
            .unwrap()
            .is_none());
        assert!(access
            .edit_chest(RIGHT, id, ChestEdit::Break, 100, |writes, slots| {
                assert_eq!(writes.len(), 2);
                assert_eq!(slots.unwrap().iter().flatten().count(), 12);
                None::<()>
            })
            .unwrap()
            .is_none());
        assert_eq!(
            [LEFT, RIGHT].map(|p| access.snapshot(p.chunk()).unwrap()),
            original
        );
        let (edit, slots) = access
            .edit_chest(RIGHT, id, ChestEdit::Break, 100, |_, slots| slots.cloned())
            .unwrap()
            .unwrap();
        assert_eq!(slots[3].as_ref().unwrap().id(), "minecraft:iron_leggings");
        assert_eq!(edit.after, WATER);
        assert_eq!(edit.neighbors.len(), 1);
        assert_eq!(edit.neighbors[0].pos, LEFT);
        assert_eq!(edit.changed_chunks, [LEFT.chunk(), RIGHT.chunk()]);
        assert_eq!(
            access.chest_layout(LEFT, |_| false).unwrap().slot_count(),
            27
        );
        let (joined, _) = access
            .edit_chest(RIGHT, WATER, place(kind), 123, |_, _| Some(()))
            .unwrap()
            .unwrap();
        assert_eq!(joined.after, id);
        assert_eq!(joined.neighbors[0].after, unsupported);
        assert_eq!(
            access.chest_layout(LEFT, |_| false).unwrap().slot_count(),
            54
        );
        assert_eq!(
            &access
                .snapshot(LEFT.chunk())
                .unwrap()
                .pending_block_entities()[&local(LEFT)],
            partner_tag
        );
        let water = access.snapshot(RIGHT.chunk()).unwrap();
        assert_eq!(water.tick_requests().len(), 1);
        assert_eq!(water.tick_requests()[0].delay, 5);
        assert_eq!(
            access
                .state
                .level(RIGHT.chunk())
                .unwrap()
                .fluid_ticks()
                .peek()
                .unwrap()
                .trigger_tick,
            128
        );
        access
            .edit_chest(RIGHT, id, ChestEdit::Break, 125, |_, slots| {
                slots.unwrap().iter().all(Option::is_none).then_some(())
            })
            .unwrap()
            .unwrap();
        access
            .edit_chest(RIGHT, WATER, place(kind), 125, |_, _| Some(()))
            .unwrap()
            .unwrap();
        assert_eq!(
            access
                .snapshot(RIGHT.chunk())
                .unwrap()
                .tick_requests()
                .len(),
            1
        );
    }
}

#[test]
fn unloaded_candidates_missing_owners_and_mismatched_light_reject_the_whole_edit() {
    let world = world(&deferred("minecraft:chests/simple_dungeon", 0), true);
    convert(&world);
    let mut access = world.level_access().unwrap();
    let border = BlockPos::new(15, 80, 8);
    let other = BlockPos::new(9, 80, 8);
    let request = place(ChestKind::Normal);
    let reject = |_: &[_], _: Option<&ChestSlots>| -> Option<()> { panic!("invalid preflight") };
    let before = access.snapshot(POS).unwrap();
    assert!(access
        .edit_chest(border, AIR, request, 0, reject)
        .unwrap()
        .is_none());
    assert!(access
        .edit_chest(other, STONE, request, 0, reject)
        .unwrap()
        .is_none());
    assert!(access
        .edit_chest(MENU_POS, CHEST, ChestEdit::Break, 0, reject)
        .unwrap()
        .is_none());
    assert_eq!(access.snapshot(POS).unwrap(), before);
    assert_eq!(access.state.holders.len(), 1);
    access
        .state
        .region
        .owned_chunk_mut(POS)
        .pending_block_entities
        .remove(&LOCAL);
    assert!(access
        .edit_chest(other, AIR, request, 0, reject)
        .unwrap()
        .is_none());
    access
        .state
        .region
        .owned_chunk_mut(POS)
        .pending_block_entities
        .clone_from(&before.pending_block_entities);
    let mut wrong = before.clone();
    wrong.set(8, 80, 8, STONE);
    access
        .state
        .light
        .register_chunk(POS, wrong.states())
        .unwrap();
    assert!(access
        .edit_chest(other, AIR, request, 0, |_, _| Some(()))
        .is_err());
    assert_eq!(access.snapshot(POS).unwrap(), before);
    assert_eq!(access.state.light.registered_block((9, 80, 8)), Some(AIR));
}
