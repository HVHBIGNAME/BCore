use super::*;
use crate::packet::read_frame;

pub(crate) fn sample(version: ProtocolVersion, name: &str) -> Vec<u8> {
    static DATA: OnceLock<serde_json::Value> = OnceLock::new();
    let data = DATA.get_or_init(|| {
        let bytes = include_bytes!("../../data/gameplay_packets_26_3.json");
        assert_eq!(
            sha256_hex(bytes),
            "73edc604a04872c4fe148cbdb27839f23ea1f6483519f70f7401a0c125914f5d"
        );
        let data: serde_json::Value = serde_json::from_slice(bytes).unwrap();
        assert_eq!(data["jar_sha256_26_2"], bcore_registry::SERVER_JAR_SHA256);
        assert_eq!(
            data["jar_sha256_26_3"],
            bcore_registry::SERVER_JAR_SHA256_26_3
        );
        assert_eq!(data["repeat_matches"], true);
        assert_eq!(data["packets_26_2"].as_object().unwrap().len(), 160);
        assert_eq!(data["packets_26_3"].as_object().unwrap().len(), 163);
        data
    });
    let field = match version {
        ProtocolVersion::V26_2 => "packets_26_2",
        ProtocolVersion::V26_3 => "packets_26_3",
    };
    let hex = data[field][name].as_str().unwrap();
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

fn check_translation(packet: Packet, name: &str) {
    let old = ProtocolVersion::V26_2;
    let before = sample(old, name);
    let after = sample(PROTOCOL_26_3, name);
    let mapped = translate_outbound_play_packet_26_2_to_26_3(packet.id(old), &before);
    assert_eq!(mapped, Some((packet.id(PROTOCOL_26_3), after)), "{name}");
}

pub(crate) fn player_capture() -> &'static serde_json::Value {
    static DATA: OnceLock<serde_json::Value> = OnceLock::new();
    DATA.get_or_init(|| {
        let bytes = include_bytes!("../../data/survival_26_3.json");
        assert_eq!(
            sha256_hex(bytes),
            "da58873f547863a28eba8496d3636186068b6cc49816bea358421ab2d8b98832"
        );
        let data: serde_json::Value = serde_json::from_slice(bytes).unwrap();
        assert_eq!(data["schema"], "bcore.player.v1");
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

pub(crate) fn player_packet(version: ProtocolVersion, name: &str) -> (i32, Vec<u8>) {
    let row = &player_capture()[version.minecraft()]["packets"][name];
    let id = row[1].as_i64().unwrap() as i32;
    let text = row[2].as_str().unwrap();
    let payload = (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect();
    (id, payload)
}

#[test]
fn native_player_frames_keep_their_direction_names_and_payloads_across_releases() {
    let old = ProtocolVersion::V26_2;
    let new = ProtocolVersion::V26_3;
    let data = player_capture();
    for (v, count) in [(old, 60), (new, 61)] {
        assert_eq!(
            data[v.minecraft()]["packets"].as_object().unwrap().len(),
            count
        );
    }
    for (key, row) in data[old.minecraft()]["packets"].as_object().unwrap() {
        let packet = Packet::ALL
            .iter()
            .copied()
            .find(|p| {
                p.state() == PacketState::Play && row[0] == p.native_name() && row[1] == p.id(old)
            })
            .unwrap();
        let before = player_packet(old, key);
        let after = player_packet(new, key);
        assert_eq!(
            data[new.minecraft()]["packets"][key][0],
            packet.native_name()
        );
        assert_eq!(after.0, packet.id(new));
        match packet.direction() {
            Direction::Clientbound => assert_eq!(
                translate_outbound_play_packet_26_2_to_26_3(before.0, &before.1),
                Some(after),
                "{key}"
            ),
            Direction::Serverbound => assert_eq!(
                translate_inbound_play_packet_26_3_to_26_2(after.0, &after.1),
                Some(before),
                "{key}"
            ),
        }
    }
}

#[test]
fn signed_entity_int_metadata_keeps_negative_air_but_ids_remain_unsigned() {
    for direction in [CodecDirection::To26_2, CodecDirection::To26_3] {
        let remap = |input: &[u8]| remap_entity_metadata_payload_26_3(input, direction);
        for value in [i32::MIN, -19, -1, 0, 300, i32::MAX] {
            let mut data = vec![1, 1, 1];
            encode_varint(value, &mut data);
            data.extend([7, 1, 0, 255]);
            assert_eq!(remap(&data).as_ref(), Some(&data));
            for n in 0..data.len() {
                assert_eq!(remap(&data[..n]), None);
            }
        }
        assert_eq!(remap(&[255, 255, 255, 255, 15, 255]), None);
        assert_eq!(remap(&[1, 1, 255, 255, 255, 255, 15, 0, 255]), None);
        assert_eq!(remap(&[1, 1, 1, 255, 255, 255, 255, 16, 255]), None);
    }
}

#[test]
fn player_actions_validate_direction_and_distinguish_the_777_only_action() {
    use crate::blocks::packets::{player_action, BlockPacket};
    use bcore_core::BlockPos;
    let v = ProtocolVersion::V26_3;
    let (id, data) = player_packet(v, "action_CHANGE_DESTROY_DIRECTION");
    assert_eq!(id, Packet::PlayPlayerAction.id(v));
    assert_eq!(
        player_action(&data, v).unwrap(),
        BlockPacket::ChangeDestroyDirection {
            pos: BlockPos::new(-17, 319, 32),
            face: 1,
            sequence: 257
        }
    );
    assert!(translate_inbound_play_packet_26_3_to_26_2(id, &data).is_none());
    for version in ProtocolVersion::ALL {
        for key in player_capture()[version.minecraft()]["packets"]
            .as_object()
            .unwrap()
            .keys()
            .filter(|key| key.starts_with("action_"))
        {
            let (_, mut data) = player_packet(version, key);
            assert!(player_action(&data, version).is_ok());
            for n in 0..data.len() {
                assert!(player_action(&data[..n], version).is_err());
            }
            data.push(0);
            assert!(player_action(&data, version).is_err());
            data.pop();
            data[9] = 6;
            assert!(player_action(&data, version).is_err());
            data[9] = 1;
            data[0] = if version == v { 9 } else { 8 };
            assert!(player_action(&data, version).is_err());
        }
    }
}

#[test]
fn container_click_predictions_match_legacy_bytes_but_do_not_become_intent() {
    use crate::blocks::packets::{parse, BlockPacket, Click, ClickKind, SB_CONTAINER_CLICK};
    for name in [
        "click_PICKUP",
        "click_QUICK_MOVE",
        "click_SWAP",
        "click_CLONE",
        "click_THROW",
        "click_QUICK_CRAFT",
        "click_PICKUP_ALL",
        "split",
        "empty_slot",
        "hashes",
    ] {
        let mut new = sample(PROTOCOL_26_3, name);
        let old = sample(ProtocolVersion::V26_2, name);
        let translate = |data: &[u8]| {
            translate_inbound_play_packet_26_3_to_26_2(
                Packet::PlayContainerClick.id(PROTOCOL_26_3),
                data,
            )
        };
        assert_eq!(
            translate(&new),
            Some((SB_CONTAINER_CLICK, old.clone())),
            "{name}"
        );
        let action = parse(SB_CONTAINER_CLICK, &old).unwrap().unwrap();
        if matches!(name, "split" | "hashes") {
            assert_eq!(
                action,
                BlockPacket::Click(Click {
                    window: 0,
                    state: 257,
                    slot: 36,
                    button: 1,
                    kind: ClickKind::Pickup
                })
            );
        }
        for n in 0..new.len() {
            assert!(translate(&new[..n]).is_none(), "{name} prefix {n}");
        }
        new.push(0);
        assert!(translate(&new).is_none());
    }
}

#[test]
fn all_shared_particles_and_both_vibration_destinations_match_native_codecs() {
    let keys: serde_json::Value =
        serde_json::from_str(include_str!("../../data/particles_26_3.json")).unwrap();
    let mut shared = 0;
    for key in keys["keys_26_3"].as_array().unwrap() {
        let name = format!("particle_{}", key.as_str().unwrap());
        let reverse = remap_entity_metadata_payload_26_3(
            &sample(PROTOCOL_26_3, &name),
            CodecDirection::To26_2,
        );
        if keys["keys_26_2"].as_array().unwrap().contains(key) {
            shared += 1;
            check_translation(Packet::PlaySetEntityData, &name);
            assert_eq!(
                reverse,
                Some(sample(ProtocolVersion::V26_2, &name)),
                "{name}"
            );
        } else {
            assert!(reverse.is_none(), "26.3-only particle {name}");
        }
    }
    assert_eq!(shared, 125);
    for name in ["particle_mixed_list", "particle_vibration_entity"] {
        check_translation(Packet::PlaySetEntityData, name);
    }
    for name in ["level_flame", "level_item", "level_block"] {
        check_translation(Packet::PlayLevelParticles, name);
    }
}

#[test]
fn invalid_options_counts_and_trailing_payloads_are_not_translated() {
    for (packet, name) in [
        (Packet::PlayLevelParticles, "level_block"),
        (Packet::PlaySetEntityData, "particle_mixed_list"),
        (Packet::PlayLightUpdate, "light"),
        (Packet::PlayRespawn, "respawn_previous"),
    ] {
        let old = ProtocolVersion::V26_2;
        let mut data = sample(old, name);
        for cut in 0..data.len() {
            assert!(
                translate_outbound_play_packet_26_2_to_26_3(packet.id(old), &data[..cut]).is_none(),
                "{name} {cut}"
            );
        }
        data.push(0);
        assert!(
            translate_outbound_play_packet_26_2_to_26_3(packet.id(old), &data).is_none(),
            "{name}"
        );
    }
    for invalid in [
        &[1, 8, 16, 125, 255][..],
        &[1, 8, 17, 0x81, 0x20, 255],
        &[1, 8, 16, 55, 2, 0, 255],
    ] {
        assert!(translate_outbound_play_packet_26_2_to_26_3(99, invalid).is_none());
    }
}

#[test]
fn translated_join_inventory_and_item_entities_match_both_java_servers() {
    for (packet, name) in [
        (Packet::PlayGameEvent, "load_start"),
        (Packet::PlayLightUpdate, "light"),
        (Packet::PlaySetPlayerInventory, "inventory"),
        (Packet::PlayContainerSetSlot, "slot"),
        (Packet::PlayContainerSetContent, "content"),
        (Packet::PlayContainerSetContent, "initial"),
        (Packet::PlaySetCursorItem, "cursor"),
        (Packet::PlayAddEntity, "spawn"),
        (Packet::PlaySetEntityData, "item_metadata"),
        (Packet::PlayTakeItemEntity, "pickup"),
        (Packet::PlayRemoveEntities, "remove"),
        (Packet::PlayTeleportEntity, "teleport"),
        (Packet::PlayPlayerCombatKill, "death"),
        (Packet::PlaySetHealth, "dead"),
        (Packet::PlayRespawn, "respawn"),
        (Packet::PlayRespawn, "respawn_previous"),
    ] {
        check_translation(packet, name);
    }
    let (_, payload) =
        read_frame(&mut Cursor::new(crate::blocks::packets::initial_inventory())).unwrap();
    assert_eq!(payload, sample(ProtocolVersion::V26_2, "initial"));
    for (name, previous) in [("login", None), ("login_previous", Some(1))] {
        let data = sample(PROTOCOL_26_3, name);
        let decoded = decode_play_login_payload(&data).unwrap();
        assert_eq!(decoded.previous_game_mode, previous);
        assert_eq!(encode_play_login_payload(&decoded), data);
    }
}

#[test]
fn live_light_preserves_nibbles_and_rejects_invalid_masks() {
    let mut old = vec![0, 0, 1];
    old.extend_from_slice(&0x0200_0080u64.to_be_bytes());
    old.extend_from_slice(&[0, 0, 0, 2]);
    for fill in [0x55, 0xff] {
        encode_varint(2048, &mut old);
        old.resize(old.len() + 2048, fill);
    }
    old.push(0);
    let out = remap_light_update(&old).unwrap();
    assert_eq!(&out[..10], &[0, 0, 4, 128, 0, 0, 2, 0, 0, 0]);
    assert_eq!(&out[10..], &old[14..]);
    old[14] = 1;
    assert!(remap_light_update(&old).is_none());
    old[14] = 2;
    old[3] = 1;
    assert!(remap_light_update(&old).is_none());
}
