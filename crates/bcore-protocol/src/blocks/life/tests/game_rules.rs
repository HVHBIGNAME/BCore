use super::*;
use crate::game_rules::tests::{capture, check_packet, set, VERSIONS};
use bcore_worldgen::structure::template::Nbt;

#[test]
fn hunger_tracks_rule_change_after_tick_80() {
    let rows = capture()["rules"]["hunger"].as_array().unwrap();
    assert_eq!(rows.len(), 112);
    let server = ServerState::default();
    let player = server.join("Builder", [1; 16]);
    for trial in rows.chunks_exact(7) {
        let first = &trial[0];
        let difficulty =
            Difficulty::parse(&first[0].as_str().unwrap().to_ascii_lowercase()).unwrap();
        let enabled = first[2].as_bool().unwrap();
        set(&server, Rule::NaturalHealthRegeneration, enabled);
        let mut life = Life::default();
        life.vitals.health = 11.;
        life.vitals.food = first[1].as_i64().unwrap() as i32;
        life.vitals.saturation = if life.vitals.food == 20 { 5. } else { 0. };
        let mut damage = 0.;
        for row in trial {
            for tick in life.age + 1..=row[3].as_u64().unwrap() {
                if tick == 81 {
                    set(&server, Rule::NaturalHealthRegeneration, !enabled);
                }
                let before = life.vitals.health;
                life.tick(GameMode::Survival, difficulty, &player);
                // The Java probe records starvation damage without applying it.
                if life.vitals.health < before {
                    damage += before - life.vitals.health;
                    life.vitals.health = before;
                }
            }
            check_snapshot(&life.vitals, damage, &row[4]);
        }
    }
}

#[test]
fn damage_guards_match_every_rule_combination() {
    let server = ServerState::default();
    let player = server.join("Builder", [1; 16]);
    let rows = capture()["rules"]["damage"].as_object().unwrap();
    assert_eq!(rows.len(), 16);
    for mask in 0..16 {
        for (i, rule) in [
            Rule::DrowningDamage,
            Rule::FallDamage,
            Rule::FireDamage,
            Rule::FreezeDamage,
        ]
        .into_iter()
        .enumerate()
        {
            set(&server, rule, mask & (1 << i) != 0);
        }
        let mut protected = Vec::new();
        for (kind, name) in [
            (Damage::Fall, "fall"),
            (Damage::Drown, "drown"),
            (Damage::Freeze, "freeze"),
            (Damage::InFire, "inFire"),
            (Damage::OnFire, "onFire"),
            (Damage::Campfire, "campfire"),
            (Damage::Lava, "lava"),
            (Damage::HotFloor, "hotFloor"),
            (Damage::InWall, "inWall"),
            (Damage::Cactus, "cactus"),
            (Damage::SweetBerryBush, "sweetBerryBush"),
            (Damage::Magic, "magic"),
            (Damage::Wither, "wither"),
            (Damage::Starve, "starve"),
            (Damage::Kill, "genericKill"),
            (Damage::Void, "fellOutOfWorld"),
        ] {
            let mut life = Life::default();
            player.outbox.drain();
            life.hurt(GameMode::Survival, kind, 1., &player);
            if life.vitals.health == 20. {
                protected.push(name);
                assert!(player.outbox.is_empty());
                assert_eq!(life.cooldown, 0);
                assert_eq!(life.vitals.exhaustion, 0.);
            } else {
                assert_eq!(life.vitals.health, 19.);
            }
        }
        assert_eq!(
            rows[&mask.to_string()],
            serde_json::json!(protected),
            "mask {mask}"
        );
    }
}

fn drop_count(owner: &BlockOwner) -> usize {
    if owner.drops.is_empty() {
        return 0;
    }
    let bytes = owner
        .drops
        .snapshot(true)
        .unwrap()
        .encode(VERSIONS[0], 0)
        .unwrap();
    let root = crate::nbt::file::read(bytes.as_slice()).unwrap();
    let Nbt::List { values, .. } = &root.compound().unwrap()["Entities"] else {
        panic!("missing drop list");
    };
    values.len()
}

#[test]
fn equipment_and_restore_sample_keep_inventory_independently() {
    let bread = bcore_registry::registry_id("ITEM", "minecraft:bread").unwrap();
    let rows = capture()["rules"]["deaths"].as_array().unwrap();
    assert_eq!(rows.len(), 8);
    for row in rows {
        let mode = GameMode::parse(row[0].as_str().unwrap()).unwrap();
        let keep = row[1].as_bool().unwrap();
        for restore in [&row[5], &row[6]] {
            let server = ServerState::default();
            let mut owner = BlockOwner::new(&server).unwrap();
            let player = server.join("Builder", [1; 16]);
            set(&server, Rule::KeepInventory, keep);
            let mut ctx = player.context();
            ctx.game_mode = mode;
            ctx.life.xp = Experience {
                level: 12,
                progress: 0.625,
                total: 1234,
            };
            let inv = owner.inventories.entry(player.id).or_default();
            inv.select(7);
            inv.set(0, plain(bread, 13));
            inv.set(40, plain(bread, 9));
            // This probe calls dropEquipment directly, even for spectators.
            // The separate die() probe below exercises the spectator exemption.
            if mode == GameMode::Spectator && !keep {
                inv.drop_on_death(|stack| owner.drops.on_death(&player, &mut ctx, stack));
            }
            ctx.life.hurt(mode, Damage::Kill, f32::MAX, &player);
            owner.publish_player(&server, &player, ctx);
            assert_eq!(row[3], drop_count(&owner), "{row}");
            let inv = &owner.inventories[&player.id];
            assert_eq!(row[4], inv.get(0).is_none());
            assert_eq!(row[4], inv.get(40).is_none());

            set(&server, Rule::KeepInventory, restore[0].as_bool().unwrap());
            let mut ctx = player.context();
            owner.respawn(&server, &player, &mut ctx);
            let inv = &owner.inventories[&player.id];
            assert_eq!(restore[1], inv.selected, "{row}");
            let empty = restore[2].as_bool().unwrap();
            for (slot, count) in [(0, 13), (40, 9)] {
                let expected = if empty { None } else { plain(bread, count) };
                assert_eq!(inv.get(slot), expected.as_ref(), "{row}");
            }
            assert_eq!(restore[3], ctx.life.xp.level);
            assert_eq!(restore[4], ctx.life.xp.progress);
            assert_eq!(restore[5], ctx.life.xp.total);
        }
    }
}

#[test]
fn full_inventory_cursor_follows_keep_inventory_across_a_saved_death() {
    use crate::nbt::file::Fields;
    for version in VERSIONS {
        for restore in [true, false] {
            let server =
                ServerState::with_world(crate::world_state::World::in_memory_version(1, version));
            let mut owner = BlockOwner::new(&server).unwrap();
            let player = server.join("Builder", [1; 16]);
            set(&server, Rule::KeepInventory, true);
            let inv = owner.inventories.entry(player.id).or_default();
            for slot in (0..36).chain([40]) {
                inv.set(slot, plain(bcore_registry::item::BREAD, 64));
            }
            inv.restore_cursor(plain(bcore_registry::item::EGG, 7));
            let mut ctx = player.context();
            ctx.life
                .hurt(GameMode::Survival, Damage::Kill, f32::MAX, &player);
            owner.publish_player(&server, &player, ctx);
            assert!(owner.drops.is_empty());
            let mut ctx = player.context();
            let mut fields = Fields::new();
            let mut extra = Fields::new();
            ctx.life.save(&mut fields, &mut extra, version);
            ctx.life = Life::load(&fields, &extra, version).unwrap();
            let inv = owner.inventories.get_mut(&player.id).unwrap();
            *inv = inv.detached();
            assert_eq!(inv.cursor().unwrap().count(), 7);
            set(&server, Rule::KeepInventory, restore);
            owner.respawn(&server, &player, &mut ctx);
            let inv = owner.inventories.get_mut(&player.id).unwrap();
            assert_eq!(inv.cursor().is_some(), restore);
            assert_eq!(inv.clear(None, 0), if restore { 37 * 64 + 7 } else { 0 });
        }
    }
}

#[test]
fn hidden_death_sends_empty_combat_kill_without_broadcast() {
    let rows = capture()["rules"]["death_messages"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    for row in rows {
        let name = row[0].as_str().unwrap();
        let mode = GameMode::parse(name).unwrap();
        let show = row[1].as_bool().unwrap();
        let server = ServerState::default();
        let mut owner = BlockOwner::new(&server).unwrap();
        let player = server.join("Builder", [1; 16]);
        let observer = server.join("Observer", [2; 16]);
        set(&server, Rule::ShowDeathMessages, show);
        let mut ctx = player.context();
        ctx.game_mode = mode;
        let bread = bcore_registry::registry_id("ITEM", "minecraft:bread").unwrap();
        owner
            .inventories
            .entry(player.id)
            .or_default()
            .set(0, plain(bread, 13));
        player.outbox.drain();
        observer.outbox.drain();
        ctx.life.hurt(mode, Damage::Kill, f32::MAX, &player);
        owner.publish_player(&server, &player, ctx);
        assert_eq!(row[3], drop_count(&owner));
        assert_eq!(row[4], owner.inventories[&player.id].get(0).is_none());
        let broadcasts = observer.outbox.drain();
        let mut input = broadcasts.as_slice();
        for _ in row[2].as_array().unwrap() {
            let (id, _) = read_frame(&mut input).unwrap();
            assert_eq!(id, Packet::PlaySystemChat.id(OLD));
        }
        assert!(input.is_empty());
        let frames = player.outbox.drain();
        let mut input = frames.as_slice();
        let mut kills = 0;
        while !input.is_empty() {
            let start = input;
            let (id, _) = read_frame(&mut input).unwrap();
            if id == Packet::PlayPlayerCombatKill.id(OLD) {
                kills += 1;
                if !show {
                    for version in VERSIONS {
                        check_packet(
                            version,
                            &format!("death_{name}_false_0"),
                            &start[..start.len() - input.len()],
                        );
                    }
                }
            }
            if !show {
                assert_ne!(id, Packet::PlaySystemChat.id(OLD));
            }
        }
        assert_eq!(kills, 1);
    }
}
