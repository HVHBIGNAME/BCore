use super::*;
use crate::shared::ServerState;
use bcore_worldgen::loot::{LegacyRandom, LootRng};

const PARTNER: BlockPos = BlockPos::new(-16, 65, 32);

fn native() -> Value {
    serde_json::from_str(include_str!(
        "../../../bcore-worldgen/tests/data/double_chest_26_3.json"
    ))
    .unwrap()
}

fn layout(kind: ChestKind, side: &str, other: bool) -> ChestLayout {
    let block = |p| {
        let ty = if p == POS { side } else { "right" };
        bcore_registry::vanilla()
            .states
            .iter()
            .find(|state| {
                state.name == kind.id()
                    && state.properties["type"] == ty
                    && state.properties["facing"] == "north"
            })
            .map(|state| state.id)
    };
    ChestLayout::resolve(POS, block, |p| p == POS || other, |_| false).unwrap()
}

fn check_frame(data: &Value, name: &str, frame: Vec<u8>) {
    let [old, new] = ProtocolVersion::ALL;
    let (id, bytes) = read_frame(&mut Cursor::new(frame)).unwrap();
    assert_eq!((id, bytes.clone()), sample(data, old, name), "776 {name}");
    let mapped = translate_outbound_play_packet_26_2_to_26_3(id, &bytes).unwrap();
    assert_eq!(mapped, sample(data, new, name), "777 {name}");
}

#[test]
fn all_chest_edit_state_ids_sounds_and_destruction_events_match_their_wire_versions() {
    let data: Value = serde_json::from_slice(include_bytes!(
        "../../../bcore-worldgen/tests/data/chest_edit_26_3.json"
    ))
    .unwrap();
    let ids: Vec<u32> = serde_json::from_value(data["26.2"]["ids"].clone()).unwrap();
    assert_eq!(ids.len(), 53);
    for (i, &id) in ids.iter().enumerate() {
        check_frame(
            &data,
            &format!("state_{i}"),
            packets::encode_block_update(POS, id),
        );
    }
    for i in [17, 41] {
        check_frame(&data, &format!("place_{i}"), wire::place_sound(POS, -42));
        check_frame(
            &data,
            &format!("break_{i}"),
            packets::break_event(POS, ids[i]),
        );
    }
    let (id, mut body) = sample(&data, ProtocolVersion::V26_2, "break_17");
    for cut in 0..body.len() {
        assert!(translate_outbound_play_packet_26_2_to_26_3(id, &body[..cut]).is_none());
    }
    body[16] = 2;
    assert!(translate_outbound_play_packet_26_2_to_26_3(id, &body).is_none());
    body[16] = 0;
    body[12..16].fill(0xff);
    assert!(translate_outbound_play_packet_26_2_to_26_3(id, &body).is_none());
}

#[test]
fn ninety_visible_slots_twenty_clicks_and_native_six_row_packets() {
    let chest = layout(ChestKind::Normal, "left", true);
    let data = native();
    let rules = &data["rules"];
    assert_eq!(rules["rows"], 6);
    assert_eq!(chest.first(), PARTNER);
    assert_eq!(chest.second(), Some(POS));
    replay_clicks(rules, chest, 20);
    check_layout(rules, chest, std::iter::once(1));
    let mut inv = setup(chest);
    inv.chest.as_mut().unwrap().state = 257;
    inv.cursor = plain(item::DIAMOND_BLOCK, 3);
    check_frame(&data, "open", wire::open(13, chest));
    check_frame(&data, "content", inv.content());
    let [old, new] = ProtocolVersion::ALL;
    let (id, bytes) = sample(&data, new, "shift");
    let mapped = translate_inbound_play_packet_26_3_to_26_2(id, &bytes).unwrap();
    assert_eq!(mapped, sample(&data, old, "shift"));
    assert!(matches!(
        packets::parse(mapped.0, &mapped.1).unwrap(),
        Some(packets::BlockPacket::Click(Click {
            window: 13,
            state: 257,
            slot: 89,
            button: 0,
            kind: ClickKind::QuickMove
        }))
    ));
    for slot in [90, 91, i16::MAX] {
        let before = inv.clone();
        inv.click(
            Click {
                window: 13,
                state: 257,
                slot,
                button: 40,
                kind: ClickKind::Swap,
            },
            GameMode::Survival,
            true,
        );
        assert_eq!(inv, before);
    }
}

#[test]
fn native_open_close_packets_for_paired_and_single_normal_and_trapped_chests() {
    let data = native();
    for (kind, key) in [
        (ChestKind::Normal, "CHEST"),
        (ChestKind::Trapped, "TRAPPED_CHEST"),
    ] {
        for side in ["left", "single"] {
            let chest = layout(kind, side, true);
            let prefix = format!("{key}_{}", side.to_uppercase());
            check_frame(&data, &format!("{prefix}_title"), wire::open(13, chest));
            let mut random = LegacyRandom::new(42);
            let mut frames = Vec::new();
            for (opening, viewers) in [(true, 1), (true, 2), (false, 1), (false, 0)] {
                if (opening && viewers == 1) || (!opening && viewers == 0) {
                    let pitch = random.next_float() * 0.1 + 0.9;
                    frames.push(wire::sound(
                        chest.sound_center().unwrap(),
                        opening,
                        pitch,
                        -42,
                    ));
                }
                for pos in chest.positions() {
                    frames.push(wire::lid(pos, kind, viewers));
                }
            }
            for (n, frame) in frames.into_iter().enumerate() {
                check_frame(&data, &format!("{prefix}_{n}"), frame);
            }
        }
    }
    for side in ["left", "right"] {
        let chest = layout(ChestKind::Normal, side, false);
        assert_eq!(chest.slot_count(), 27);
        let key = format!("orphan_{}", side.to_uppercase());
        let sounds = data["rules"][key]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row[0] == "sound");
        assert_eq!(
            sounds.map(|row| row[1].clone()).collect::<Vec<_>>(),
            chest
                .sound_center()
                .into_iter()
                .flat_map(|p| [json!(p), json!(p)])
                .collect::<Vec<_>>()
        );
    }
    for v in ProtocolVersion::ALL {
        assert_eq!(
            data[v.minecraft()]["packets"].as_object().unwrap().len(),
            39
        );
    }
}

#[test]
fn trapped_chest_source_and_direct_output_match_all_six_native_directions() {
    let server = ServerState::default();
    let chest = layout(ChestKind::Trapped, "left", true);
    let data = native();
    let rows = data["rules"]["signals"].as_array().unwrap();
    assert_eq!(rows.len(), 18);
    for row in rows.iter().chain(rows.iter().rev()) {
        server.update_trapped_chest(chest, row[0].as_u64().unwrap() as usize);
        for p in chest.positions() {
            assert_eq!(row[1], server.trapped_chest_signal(p));
            let direct = Direction::ALL.map(|dir| server.trapped_chest_direct_signal(p, dir));
            assert_eq!(row[2], json!(direct));
        }
        assert_eq!(server.trapped_chest_signal(BlockPos::ZERO), 0);
    }
}
