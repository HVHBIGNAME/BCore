//! A fresh, isolated 26.3 world for manual checks with an unmodified Java client.
use std::error::Error;
use std::path::Path;

use bcore_core::{BlockPos, ChunkPos};
use bcore_protocol::chunk::{block_state, ChunkColumn};
use bcore_protocol::chunk_store::{ChunkStore, ChunkStoreVersion};
use bcore_worldgen::block_entity::{ChestKind, PendingBlockEntity};
use bcore_worldgen::lighting::GenerationLight;
use bcore_worldgen::structure::template::Nbt;
use bcore_worldgen::structure::template_pool::StructureAssets;

const SEED: i64 = 846692123413862008;

fn install(column: &mut ChunkColumn, pos: BlockPos, kind: ChestKind, right: bool) {
    let (facing, side) = (
        if kind == ChestKind::Normal {
            "north"
        } else {
            "south"
        },
        if right { "right" } else { "left" },
    );
    let state = StructureAssets::bundled()
        .blocks
        .parse_state(&format!(
            "{}[facing={facing},type={side},waterlogged=false]",
            kind.id()
        ))
        .expect("chest state");
    let (table, seed) = if right {
        ("ancient_city", -7254086727650229488)
    } else {
        ("simple_dungeon", 42)
    };
    let tag = Nbt::Compound(
        [
            ("id".into(), Nbt::String(kind.id().into())),
            ("x".into(), Nbt::Int(pos.x)),
            ("y".into(), Nbt::Int(pos.y)),
            ("z".into(), Nbt::Int(pos.z)),
            (
                "LootTable".into(),
                Nbt::String(format!("minecraft:chests/{table}")),
            ),
            ("LootTableSeed".into(), Nbt::Long(seed)),
        ]
        .into(),
    );
    let (x, y, z) = pos.local();
    let (x, z) = (x as usize, z as usize);
    assert!(column.set(x, y, z, state));
    assert!(column.set_pending_block_entity(
        pos.chunk(),
        x,
        y,
        z,
        PendingBlockEntity::from_nbt(&tag)
    ));
    assert!(column
        .materialize_block_entity_for(ChunkStoreVersion::V26_3, pos.chunk(), x, y, z)
        .unwrap());
}

fn main() -> Result<(), Box<dyn Error>> {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .canonicalize()?;
    let name = std::env::args()
        .nth(1)
        .ok_or("usage: chest_fixture <new-directory-name> [--item-damage|--item-flow]")?;
    let mode = std::env::args().nth(2);
    if !matches!(
        mode.as_deref(),
        None | Some("--item-damage" | "--item-flow")
    ) {
        return Err("expected --item-damage or --item-flow".into());
    }
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return Err("expected a directory name using letters, digits and hyphens".into());
    }
    let path = target.join(format!("chest-fixture-{name}"));
    std::fs::create_dir(&path)?;
    let store = ChunkStore::at_26_3(&path);
    store.prepare_world(SEED)?;
    let mut columns = Vec::new();
    let mut light = GenerationLight::default();
    for (cx, cz) in bcore_protocol::world::chunks_in_view(0, 0, 2) {
        let key = ChunkPos::new(cx, cz);
        let mut column = ChunkColumn::flat();
        for x in 0..16 {
            for z in 0..16 {
                assert!(column.set(x, 64, z, block_state::STONE));
            }
        }
        if mode.as_deref() == Some("--item-damage") && (cx, cz) == (0, 0) {
            let blocks = bcore_worldgen::block_predicate::catalog();
            for (x, z, name) in [
                (4, 6, "fire"),
                (6, 6, "lava"),
                (8, 6, "cactus"),
                (10, 6, "fire"),
                (10, 8, "water"),
                (12, 6, "soul_fire"),
            ] {
                assert!(column.set(x, 65, z, blocks.default_state(name).unwrap()));
            }
        }
        if mode.as_deref() == Some("--item-flow") && (cx, cz) == (0, 0) {
            let blocks = bcore_worldgen::block_predicate::catalog();
            for (start, name) in [(4, "water"), (9, "lava")] {
                let liquid = blocks.definition(name)?;
                for x in start..=start + 4 {
                    for z in 5..=10 {
                        let state = if x == start + 4 || z == 10 {
                            block_state::STONE
                        } else {
                            liquid.with_property(
                                liquid.default_state,
                                "level",
                                &(x - start).to_string(),
                            )?
                        };
                        assert!(column.set(x, 65, z, state));
                    }
                }
            }
        }
        for x in [15, 16] {
            if key == BlockPos::new(x, 65, 6).chunk() {
                install(
                    &mut column,
                    BlockPos::new(x, 65, 6),
                    ChestKind::Normal,
                    x == 16,
                );
                install(
                    &mut column,
                    BlockPos::new(x, 65, 2),
                    ChestKind::Trapped,
                    x == 15,
                );
            }
        }
        light
            .initialize_chunk(key, column.states())
            .expect("initialize light");
        columns.push((key, column));
    }
    for (key, _) in &columns {
        light.propagate_chunk(*key).expect("propagate light");
    }
    for (key, mut column) in columns {
        assert!(column.set_light(light.chunk_light(key)));
        store.save(key.x, key.z, &column)?;
        assert_eq!(store.load(key.x, key.z)?, Some(column));
    }
    println!("--seed {SEED} --view-distance 2 --world {}", path.display());
    println!("tp <player> 15.5 65 4.5 0 30   /   tp <player> 15.5 65 4.5 180 30");
    Ok(())
}
