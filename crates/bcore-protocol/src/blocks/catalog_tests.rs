//! Native 776/777 menu and entity payloads, in each version's own registry order.
use super::{hex, read_frame, Digest, Sha256, Value};
use crate::blocks::{bindings, packets::*, stack, GameAction};
use crate::chunk_store::ChunkStoreVersion;
use crate::entity::{encode_entity_metadata, MetadataEntry};
use crate::protocol::{Packet, ProtocolVersion};
use crate::protocol_26_3::{
    translate_inbound_play_packet_26_3_to_26_2 as legacy,
    translate_outbound_play_packet_26_2_to_26_3 as modern,
};
use crate::protocol_stream::{decode_input, PlayInput};
use bcore_core::varint::encode_varint;
use bcore_worldgen::loot::LootEngine;
use std::sync::OnceLock;

const OLD: ProtocolVersion = ProtocolVersion::V26_2;
const NEW: ProtocolVersion = ProtocolVersion::V26_3;

#[test]
fn poplar_placements_match_all_thirty_native_updates() {
    let data: Value = serde_json::from_str(include_str!("../../data/poplar_26_3.json")).unwrap();
    assert_eq!(data["repeat_matches"], true);
    let faces = [
        ("down", 15, 63, 0),
        ("up", 15, 65, 0),
        ("north", 15, 64, -1),
        ("south", 15, 64, 1),
        ("west", 14, 64, 0),
        ("east", 16, 64, 0),
    ];
    for (name, row) in data["rules"].as_object().unwrap() {
        let item = bcore_registry::gameplay_item_id(&format!("minecraft:{name}")).unwrap();
        assert!(item as usize >= bcore_registry::vanilla().registries["ITEM"].len());
        assert!(bindings::block_item(item, 65).is_none());
        for (face, (dir, x, y, z)) in faces.into_iter().enumerate() {
            let state = bindings::placement_state(item, 64, face as u8).unwrap();
            assert!(bindings::basic_state(state));
            let frame = encode_block_update(bcore_core::BlockPos::new(x, y, z), state);
            let (id, body) = read_frame(&mut frame.as_slice()).unwrap();
            let native = &data["packets"][format!("{name}/{dir}")];
            assert_eq!(
                modern(id, &body).unwrap(),
                (native[1].as_i64().unwrap() as i32, hex(&native[2]))
            );
            assert_eq!(
                row["states"][face],
                bcore_registry::remap_worldgen_state_to_26_3(state).unwrap()
            );
        }
    }
}
const COLUMNS: [Packet; 6] = [
    Packet::PlaySetPlayerInventory,
    Packet::PlaySetCreativeModeSlot,
    Packet::PlaySetCursorItem,
    Packet::PlayContainerSetSlot,
    Packet::PlaySetEntityData,
    Packet::PlayContainerClick,
];

fn fixture() -> &'static Value {
    static FIXTURE: OnceLock<Value> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let bytes = include_bytes!("../../../bcore-worldgen/tests/data/item_catalog_26_3.json");
        assert_eq!(
            format!("{:x}", Sha256::digest(bytes)),
            "1b986ace6d37918aff9b7f1ad428cb5e2de2713603a0a0a9a2ec09658e4eb9fe"
        );
        let data: Value = serde_json::from_slice(bytes).unwrap();
        assert_eq!(data["schema"], "bcore.item-catalog.v1");
        assert_eq!(data["repeat_matches"], true);
        for version in ProtocolVersion::ALL {
            let native = &data[version.minecraft()];
            assert_eq!(native["jar_sha256"], version.jar_sha256());
            for (i, packet) in COLUMNS.into_iter().enumerate() {
                assert_eq!(native["columns"][i][0], packet.native_name());
                assert_eq!(native["columns"][i][1], packet.id(version));
            }
        }
        data
    })
}

fn action(version: ProtocolVersion, packet: Packet, data: Vec<u8>) -> BlockPacket {
    let decoded = decode_input(version, packet.id(version), data).unwrap();
    let PlayInput::Action(GameAction::Block(action)) = decoded else {
        panic!("missing {packet:?}")
    };
    action
}

fn check_inbound(version: ProtocolVersion, row: &Value, gameplay: u32, count: u8) {
    let prediction = BlockPacket::Click(Click {
        window: 0,
        state: 257,
        slot: 36,
        button: 0,
        kind: ClickKind::Pickup,
    });
    let creative = BlockPacket::Creative {
        slot: 0,
        stack: stack::plain_for(
            if version == NEW {
                ChunkStoreVersion::V26_3
            } else {
                ChunkStoreVersion::V26_2
            },
            gameplay,
            count,
        ),
    };
    for (index, expected) in [(1, creative), (5, prediction)] {
        let packet = COLUMNS[index];
        let payload = hex(&row[index]);
        assert_eq!(action(version, packet, payload.clone()), expected);
        if version == NEW {
            let mapped = legacy(packet.id(NEW), &payload);
            if bcore_registry::registry_key("ITEM", gameplay).is_some() {
                let original = &fixture()["26.2"]["payloads"][gameplay as usize - 1][index];
                assert_eq!(mapped, Some((packet.id(OLD), hex(original))));
            } else {
                assert!(mapped.is_none());
            }
        }
    }
}

fn check_outbound(version: ProtocolVersion, row: &Value, item: &bcore_worldgen::loot::ItemStack) {
    let mut body = Vec::new();
    stack::write(&mut body, Some(item));
    let metadata = encode_entity_metadata(
        513,
        &[MetadataEntry {
            index: 8,
            type_id: 7,
            value: body.clone(),
        }],
    );
    let inventory = inventory_slot(8, Some(item));
    let slot = [&[1, 0x81, 2, 0, 26][..], &body].concat();
    let frames = [
        (0, read_frame(&mut inventory.as_slice()).unwrap()),
        (2, (COLUMNS[2].id(OLD), body)),
        (3, (COLUMNS[3].id(OLD), slot)),
        (4, read_frame(&mut metadata.as_slice()).unwrap()),
    ];
    for (index, (id, bytes)) in frames {
        let actual = if version == NEW {
            modern(id, &bytes).unwrap()
        } else {
            (id, bytes)
        };
        assert_eq!(
            actual,
            (COLUMNS[index].id(version), hex(&row[index])),
            "{} {:?}",
            item.id(),
            COLUMNS[index]
        );
    }
}

#[test]
fn all_nonempty_types_match_six_native_packets_and_round_trip_strict_nbt() {
    for (version, store, count) in [
        (OLD, ChunkStoreVersion::V26_2, 1536),
        (NEW, ChunkStoreVersion::V26_3, 1657),
    ] {
        let rows = fixture()[version.minecraft()]["payloads"]
            .as_array()
            .unwrap();
        assert_eq!(rows.len(), count);
        let engine = LootEngine::vanilla_for(store.worldgen()).unwrap();
        assert!(stack::plain_for(store, 0, 1).is_none());
        let mut admitted = 0;
        for (i, row) in rows.iter().enumerate() {
            let native = i as u32 + 1;
            let item = engine.item_stack_by_id(native, 1).unwrap();
            let id = item.gameplay_id();
            let limit = item.max_stack_size() as u8;
            let full = stack::plain_for(store, id, limit).unwrap();
            assert_eq!(full.numeric_id(), native);
            assert!(stack::plain_for(store, id, 0).is_none());
            assert!(stack::plain_for(store, id, limit + 1).is_none());
            let tag = stack::stack_tag(store, &full).unwrap();
            assert_eq!(stack::read_stack(store, &tag).unwrap(), full);
            check_inbound(version, row, id, limit);
            check_outbound(version, row, &full);
            if id >= 1537 {
                admitted += usize::from(bindings::creative_stack(&full));
                let old = ChunkStoreVersion::V26_2;
                assert!(stack::plain_for(old, id, 1).is_none());
                assert!(stack::read_stack(old, &tag).is_err());
                assert!(stack::stack_tag(old, &full).is_err());
            }
        }
        assert_eq!(admitted, if version == NEW { 118 } else { 0 });
    }
}

#[test]
fn native_predictions_accept_exclusive_component_hashes_without_creating_stacks() {
    let row = &fixture()["26.3"]["exclusive"];
    let packet = Packet::PlayContainerClick;
    let data = hex(&row[2]);
    assert_eq!(row[0], packet.native_name());
    assert_eq!(row[1], packet.id(NEW));
    assert!(legacy(packet.id(NEW), &data).is_none());
    assert!(matches!(
        action(NEW, packet, data.clone()),
        BlockPacket::Click(Click {
            state: 257,
            slot: 36,
            ..
        })
    ));
    for end in 0..data.len() {
        assert!(decode_input(NEW, packet.id(NEW), data[..end].to_vec()).is_err());
    }
    let mut trailing = data;
    trailing.push(0);
    assert!(decode_input(NEW, packet.id(NEW), trailing).is_err());
}

#[test]
fn negative_creative_slots_decode_native_throw_stacks_in_both_registries() {
    let bytes = include_bytes!("../../data/creative_drop_26_3.json");
    assert_eq!(
        format!("{:x}", Sha256::digest(bytes)),
        "dfdd0e1fbfcca5dd4f04b9647368e45ac700bd8f47bcd0c498788634bc2a10f9"
    );
    let data: Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!(data["schema"], "bcore.creative-drop.v1");
    assert_eq!(data["repeat_matches"], true);
    let packet = Packet::PlaySetCreativeModeSlot;
    for version in [OLD, NEW] {
        let native = &data[version.minecraft()];
        assert_eq!(native["jar_sha256"], version.jar_sha256());
        let rows = native["packets"].as_object().unwrap();
        assert_eq!(rows.len(), 7);
        for (key, row) in rows {
            let data = hex(&row[2]);
            assert_eq!(row[1], packet.id(version));
            if !key.starts_with('-') {
                assert!(decode_input(version, packet.id(version), data).is_err());
                continue;
            }
            for n in 0..data.len() {
                assert!(decode_input(version, packet.id(version), data[..n].to_vec()).is_err());
            }
            let BlockPacket::CreativeDrop(stack) = action(version, packet, data.clone()) else {
                panic!("{key}")
            };
            if key.ends_with("/0") {
                assert!(stack.is_none());
            } else {
                let item = stack.unwrap();
                assert_eq!(
                    item.count(),
                    key.rsplit('/').next().unwrap().parse::<i32>().unwrap()
                );
                if key.contains("IRON_PICKAXE") {
                    assert_eq!(item.id(), "minecraft:iron_pickaxe");
                    assert_eq!(item.persistent_patch()["minecraft:damage"], 41);
                    assert_eq!(bindings::creative_stack(&item), version == NEW);
                } else {
                    assert_eq!(item.id(), "minecraft:bread");
                    assert!(bindings::creative_stack(&item));
                }
            }
            let mut trailing = data;
            trailing.push(0);
            assert!(decode_input(version, packet.id(version), trailing).is_err());
        }
    }
}

#[test]
fn creative_components_match_native_inventory_and_survive_nbt() {
    let bytes = include_bytes!("../../data/creative_patch_26_3.json");
    assert_eq!(
        format!("{:x}", Sha256::digest(bytes)),
        "11a0fb3ceac79f9705487d26db88faad3b0123776f3b6fbd56cd5e6facb929d4"
    );
    let creative: Value = serde_json::from_slice(bytes).unwrap();
    let chest: Value = serde_json::from_str(include_str!(
        "../../../bcore-worldgen/tests/data/chest_loot_26_3.json"
    ))
    .unwrap();
    for (version, store) in [
        (OLD, ChunkStoreVersion::V26_2),
        (NEW, ChunkStoreVersion::V26_3),
    ] {
        let native = &creative[version.minecraft()];
        assert_eq!(native["jar_sha256"], version.jar_sha256());
        let packet = Packet::PlaySetCreativeModeSlot;
        for (key, expected) in chest["samples"].as_object().unwrap() {
            let row = &native["packets"][key];
            assert_eq!(row[1], packet.id(version));
            let data = hex(&row[2]);
            for end in 0..data.len() {
                assert!(decode_input(version, packet.id(version), data[..end].to_vec()).is_err());
            }
            let BlockPacket::Creative {
                slot: 0,
                stack: Some(item),
            } = action(version, packet, data)
            else {
                panic!("{key}")
            };
            assert_eq!(&item.to_json(), expected);
            let tag = stack::stack_tag(store, &item).unwrap();
            assert_eq!(stack::read_stack(store, &tag).unwrap(), item);
            let (id, body) = read_frame(&mut inventory_slot(8, Some(&item)).as_slice()).unwrap();
            let actual = if version == NEW {
                modern(id, &body).unwrap()
            } else {
                (id, body)
            };
            assert_eq!(
                actual.1,
                hex(&chest[version.minecraft()]["packets"][key][2])
            );
        }
    }
}

#[test]
fn creative_rejects_duplicate_entries_invalid_values_and_component_length_errors() {
    let packet = Packet::PlaySetCreativeModeSlot;
    for patch in [
        &[0, 1, 3][..],
        &[2, 0, 3, 1, 1, 3, 1, 2],
        &[1, 0, 3, 2, 1, 2],
        &[1, 0, 3, 0, 1],
        &[1, 0, 65, 1, 5],
        &[1, 0, 63, 1, 0],
        &[1, 0, 63, 1, 9],
        &[1, 0, 121, 1, 1],
        &[1, 0, 13, 5, 2, 0, 1, 0, 2],
        &[1, 0, 13, 3, 1, 43, 1],
        &[1, 0, 13, 3, 1, 0, 0],
        &[1, 0, 53, 5, 1, 46, 0, 0, 0],
        &[1, 0, 53, 5, 1, 1, 0, 0, 1],
        &[1, 0, 55, 1, 33],
    ] {
        let data = [&[0, 36, 1, 1][..], patch].concat();
        assert!(
            decode_input(NEW, packet.id(NEW), data).is_err(),
            "{patch:?}"
        );
    }
}

#[test]
fn out_of_registry_creative_and_prediction_ids_are_rejected_in_each_version() {
    for (version, end, components) in [(OLD, 1537, 111), (NEW, 1658, 122)] {
        let reject = |packet: Packet, data| {
            assert!(decode_input(version, packet.id(version), data).is_err())
        };
        for id in [0, -1, end, i32::MAX] {
            let mut data = vec![0, 36, 1];
            encode_varint(id, &mut data);
            data.extend([0, 0]);
            reject(Packet::PlaySetCreativeModeSlot, data);
            let mut data = vec![0, 1, 0, 36, 0, 0, 0, 1];
            encode_varint(id, &mut data);
            data.extend([1, 0, 0]);
            reject(Packet::PlayContainerClick, data);
        }
        let mut data = vec![0, 1, 0, 36, 0, 0, 0, 1, 1, 1, 0, 1];
        data.push(components);
        reject(Packet::PlayContainerClick, data);
    }
}

fn nested(v: ProtocolVersion, name: &str, packet: Packet) -> Vec<u8> {
    static DATA: OnceLock<Value> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        let bytes = include_bytes!("../../data/nested_item_26_3.json");
        assert_eq!(
            format!("{:x}", Sha256::digest(bytes)),
            "ff137e1fe88fd1c6fdc7c54da47aac7948ddabd777e111b9698625257d9d7f23"
        );
        let data: Value = serde_json::from_slice(bytes).unwrap();
        assert_eq!(data["schema"], "bcore.nested-item.v1");
        assert_eq!(data["repeat_matches"], true);
        for (version, size) in [(OLD, 36), (NEW, 70)] {
            let native = &data[version.minecraft()];
            assert_eq!(native["jar_sha256"], version.jar_sha256());
            assert_eq!(native["packets"].as_object().unwrap().len(), size);
        }
        data
    });
    let suffix = match packet {
        Packet::PlaySetCreativeModeSlot => "creative",
        Packet::PlaySetCursorItem => "cursor",
        _ => unreachable!(),
    };
    let row = &data[v.minecraft()]["packets"][format!("{name}/{suffix}")];
    assert_eq!(row[0], packet.native_name());
    assert_eq!(row[1], packet.id(v));
    hex(&row[2])
}

#[test]
fn native_decorations_use_legacy_bricks_for_absent_sides_and_rewrite_component_lengths() {
    let creative = Packet::PlaySetCreativeModeSlot;
    let cursor = Packet::PlaySetCursorItem;
    for mask in 1..16 {
        let pattern = format!("pot/{mask}");
        let full = if mask == 15 {
            pattern.clone()
        } else {
            format!("brick/{mask}")
        };
        let old = nested(OLD, &pattern, cursor);
        assert_eq!(
            modern(cursor.id(OLD), &old),
            Some((cursor.id(NEW), nested(NEW, &full, cursor)))
        );
        for name in [&pattern, &full] {
            let data = nested(NEW, name, creative);
            assert_eq!(
                legacy(creative.id(NEW), &data),
                Some((creative.id(OLD), nested(OLD, &pattern, creative)))
            );
            let inline = nested(NEW, name, cursor);
            assert_eq!(
                crate::protocol_26_3::remap_cursor_item_payload(
                    &inline,
                    crate::item_components::CodecDirection::To26_2
                ),
                Some(old.clone())
            );
            for end in 0..data.len() {
                assert!(legacy(creative.id(NEW), &data[..end]).is_none());
            }
        }
    }
    let mut data = nested(NEW, "pot/1", creative);
    for length in [0, 8, 10, 127] {
        data[8] = length;
        assert!(legacy(creative.id(NEW), &data).is_none());
    }
    data[8] = 9;
    data[12] = 2; // a template count a legacy decoration cannot express
    assert!(legacy(creative.id(NEW), &data).is_none());
}

#[test]
fn nested_templates_keep_gaps_damage_and_extended_ids_through_the_outer_patch() {
    let creative = Packet::PlaySetCreativeModeSlot;
    let cursor = Packet::PlaySetCursorItem;
    let cushion = bcore_registry::gameplay_item_id("minecraft:blue_cushion").unwrap();
    let mut id = Vec::new();
    encode_varint(cushion as i32, &mut id);
    assert_eq!(id.len(), 2);
    for (case, count) in [("bundle", 1), ("box", 1), ("full", 27)] {
        let common = format!("shared/{case}");
        let exclusive = format!("exclusive/{case}");
        let mut internal = nested(OLD, &common, cursor);
        assert_eq!(
            modern(cursor.id(OLD), &internal),
            Some((cursor.id(NEW), nested(NEW, &common, cursor)))
        );
        let packet = nested(NEW, &common, creative);
        assert_eq!(
            legacy(creative.id(NEW), &packet),
            Some((creative.id(OLD), nested(OLD, &common, creative)))
        );
        // Replace the 776 cherry-log template only; all enclosing templates
        // and the inline patch on the sword come from the actual 776 packet.
        let mut replaced = 0;
        for at in 0..=internal.len() - 5 {
            if internal[at..at + 5] == [0xa6, 1, 7, 0, 0] {
                internal[at..at + 2].copy_from_slice(&id);
                replaced += 1;
            }
        }
        assert_eq!(replaced, count);
        assert_eq!(
            modern(cursor.id(OLD), &internal),
            Some((cursor.id(NEW), nested(NEW, &exclusive, cursor)))
        );
        assert!(legacy(creative.id(NEW), &nested(NEW, &exclusive, creative)).is_none());
    }
}
