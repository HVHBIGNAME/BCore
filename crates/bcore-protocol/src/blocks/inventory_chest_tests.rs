use super::*;
use crate::blocks::{packets::chest as wire, stack::plain};
use crate::packet::read_frame;
use crate::protocol::{Packet, ProtocolVersion};
use crate::protocol_26_3::{
    translate_inbound_play_packet_26_3_to_26_2, translate_outbound_play_packet_26_2_to_26_3,
};
use bcore_core::BlockPos;
use bcore_registry::item;
use bcore_worldgen::block_entity::ChestKind;
use bcore_worldgen::block_predicate::Direction;
use bcore_worldgen::loot::LootEngine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::Cursor;

#[path = "inventory_pair_tests.rs"]
mod pair;

const POS: BlockPos = BlockPos::new(-17, 65, 32);

fn capture() -> Value {
    let bytes = include_bytes!("../../data/chest_menu_26_3.json");
    assert_eq!(
        format!("{:x}", Sha256::digest(bytes)),
        "8ebe2c9f715dcb7d4bd21fbc221973a49967741c830376cc0da91ae94c71f990"
    );
    let data: Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!(data["repeat_matches"], true);
    assert_eq!(data["schema"], "bcore.chest-menu.v1");
    data
}

fn setup(layout: ChestLayout) -> Inventory {
    let mut slots = vec![None; layout.slot_count()];
    slots[0] = plain(item::DIAMOND_BLOCK, 7);
    slots[1] = plain(item::BREAD, 63);
    if layout.second().is_some() {
        slots[26] = plain(item::EGG, 14);
        slots[27] = plain(item::DIAMOND_BLOCK, 5);
        slots[53] = plain(item::BREAD, 21);
    }
    let mut inv = Inventory {
        counter: 12,
        ..Inventory::default()
    };
    inv.set(0, plain(item::BREAD, 9));
    inv.set(8, plain(item::DIAMOND_BLOCK, 62));
    inv.set(9, plain(item::DIAMOND_BLOCK, 4));
    assert_eq!(inv.open_chest(layout, slots.into(), 0, false), 13);
    inv
}

fn snapshot(inv: &Inventory) -> Value {
    let mut result = json!({});
    let mut record = |name: &str, stack: Option<&ItemStack>| {
        if let Some(s) = stack {
            result[name] = json!([s.id(), s.count()]);
        }
    };
    for (i, slot) in inv.visible().enumerate() {
        record(&i.to_string(), slot.as_ref());
    }
    record("cursor", inv.cursor.as_ref());
    record("offhand", inv.get(40));
    result
}

fn replay_clicks(rules: &Value, layout: ChestLayout, count: usize) {
    let mut inv = setup(layout);
    assert_eq!(rules["state"], inv.menu_state());
    assert_eq!(rules["initial"], snapshot(&inv));
    for row in rules["clicks"].as_array().unwrap() {
        let kind = [
            ClickKind::Pickup,
            ClickKind::QuickMove,
            ClickKind::Swap,
            ClickKind::Clone,
            ClickKind::Throw,
            ClickKind::QuickCraft,
            ClickKind::PickupAll,
        ][row[0].as_u64().unwrap() as usize];
        let click = Click {
            window: 13,
            state: inv.menu_state(),
            kind,
            slot: row[1].as_i64().unwrap() as i16,
            button: row[2].as_u64().unwrap() as u8,
        };
        assert_eq!(inv.click(click, GameMode::Survival, true), None);
        assert_eq!(snapshot(&inv), row[3], "{click:?}");
    }
    assert_eq!(rules["clicks"].as_array().unwrap().len(), count);
}

fn check_layout(rules: &Value, chest: ChestLayout, windows: impl Iterator<Item = i32>) {
    let mut inv = Inventory::default();
    for i in 0..36 {
        inv.set(i, plain(item::BREAD, i + 1));
    }
    let slots: Arc<[Slot]> = (0..chest.slot_count())
        .map(|n| plain(item::DIAMOND_BLOCK, n as u8 + 1))
        .collect();
    for window in windows {
        assert_eq!(window, inv.open_chest(chest, Arc::clone(&slots), 0, false));
        assert_eq!(inv.menu_state(), 1);
        let layout: Vec<_> = inv
            .visible()
            .flatten()
            .map(|s| {
                if s.numeric_id() == item::BREAD {
                    s.count() - 1
                } else {
                    -s.count()
                }
            })
            .collect();
        assert_eq!(rules["layout"], json!(layout));
        inv.close();
    }
}

#[test]
fn native_chest_layout_window_counter_and_all_nineteen_click_snapshots() {
    let data = capture();
    let rules = &data["rules"];
    let chest = ChestLayout::single(POS);
    replay_clicks(rules, chest, 19);
    let windows = rules["windows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap() as i32);
    check_layout(rules, chest, windows);
}

fn sample(data: &Value, v: ProtocolVersion, name: &str) -> (i32, Vec<u8>) {
    let row = &data[v.minecraft()]["packets"][name];
    let id = row[1].as_i64().unwrap() as i32;
    let bytes = row[2].as_str().unwrap();
    (
        id,
        (0..bytes.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&bytes[i..i + 2], 16).unwrap())
            .collect(),
    )
}

#[test]
fn chest_screens_lid_block_ids_sounds_and_slot_contents_match_both_jvms() {
    let data = capture();
    let chest = ChestLayout::single(POS);
    let mut inv = setup(chest);
    inv.chest.as_mut().unwrap().state = 257;
    inv.cursor = plain(item::DIAMOND_BLOCK, 3);
    let [old, new] = ProtocolVersion::ALL;
    for (key, frame) in [
        ("open", wire::open(13, chest)),
        ("close", wire::close(13)),
        ("content", inv.content()),
        ("lid_0", wire::lid(POS, ChestKind::Normal, 0)),
        ("lid_1", wire::lid(POS, ChestKind::Normal, 1)),
        ("lid_2", wire::lid(POS, ChestKind::Normal, 2)),
        (
            "sound_Open",
            wire::sound(chest.sound_center().unwrap(), true, 0.95, -42),
        ),
        (
            "sound_Close",
            wire::sound(chest.sound_center().unwrap(), false, 0.95, -42),
        ),
    ] {
        let (id, bytes) = read_frame(&mut Cursor::new(frame)).unwrap();
        assert_eq!((id, bytes.clone()), sample(&data, old, key));
        let translated = |bytes| translate_outbound_play_packet_26_2_to_26_3(id, bytes);
        assert_eq!(translated(&bytes), Some(sample(&data, new, key)), "{key}");
        if id == Packet::PlayBlockEvent.id(old) || id == Packet::PlaySound.id(old) {
            for n in 0..bytes.len() {
                assert_eq!(translated(&bytes[..n]), None, "{key} prefix {n}");
            }
            let mut extra = bytes.clone();
            extra.push(0);
            assert_eq!(translated(&extra), None);
        }
    }
    for key in ["shift", "client_close"] {
        let (id, bytes) = sample(&data, new, key);
        let mapped = translate_inbound_play_packet_26_3_to_26_2(id, &bytes).unwrap();
        assert_eq!(mapped, sample(&data, old, key));
        match packets::parse(mapped.0, &mapped.1).unwrap().unwrap() {
            packets::BlockPacket::Click(Click {
                window: 13,
                state: 257,
                slot: 62,
                button: 0,
                kind: ClickKind::QuickMove,
            }) => assert_eq!(key, "shift"),
            packets::BlockPacket::Close { window: 13 } => assert_eq!(key, "client_close"),
            other => panic!("wrong request {other:?}"),
        }
    }
}

#[test]
fn patches_are_part_of_identity_and_limits_apply_to_merge_clone_drag_and_pickup() {
    let engine = LootEngine::vanilla().unwrap();
    let bottle = |amp: i32, n: i32| {
        engine.item_stack_from_json(&json!({
        "id":"minecraft:ominous_bottle", "count":n, "components":{"minecraft:ominous_bottle_amplifier":amp}
    })).unwrap()
    };
    let mut inv = Inventory::default();
    inv.set(0, bottle(3, 63));
    assert_eq!(inv.insert(bottle(4, 2).unwrap()), 2);
    assert_eq!(inv.get(0), bottle(3, 63).as_ref());
    assert_eq!(inv.get(1), bottle(4, 2).as_ref());
    inv.set(2, plain(item::EGG, 14));
    assert!(plain(item::EGG, 17).is_none());
    assert_eq!(inv.insert(plain(item::EGG, 9).unwrap()), 9);
    assert_eq!(inv.get(2).unwrap().count(), 16);
    assert_eq!(inv.get(3).unwrap().count(), 7);
    let mut slots = vec![None; 27];
    slots[0] = bottle(3, 3);
    slots[1] = plain(item::IRON_LEGGINGS, 1);
    inv.open_chest(ChestLayout::single(POS), slots.into(), 8, false);
    let act = |inv: &mut Inventory, slot, button, kind| {
        let click = Click {
            slot,
            button,
            kind,
            window: 1,
            state: inv.menu_state(),
        };
        inv.click(click, GameMode::Creative, false);
    };
    act(&mut inv, 0, 0, ClickKind::QuickMove);
    assert_eq!(inv.get(0), bottle(3, 64).as_ref());
    assert_eq!(inv.get(1), bottle(4, 2).as_ref());
    assert_eq!(inv.get(8), bottle(3, 2).as_ref());
    act(&mut inv, 1, 2, ClickKind::Clone);
    assert_eq!(inv.cursor.as_ref().unwrap().count(), 1);
    act(&mut inv, 2, 0, ClickKind::Pickup);
    act(&mut inv, 57, 2, ClickKind::Clone);
    assert_eq!(inv.cursor.as_ref().unwrap().count(), 16);
    for (slot, button) in [(-999, 8), (4, 9), (27, 9), (-999, 10)] {
        act(&mut inv, slot, button, ClickKind::QuickCraft);
    }
    assert_eq!(inv.get(9), plain(item::EGG, 16).as_ref());
    assert_eq!(inv.chest().unwrap().slots[4], plain(item::EGG, 16));
}
