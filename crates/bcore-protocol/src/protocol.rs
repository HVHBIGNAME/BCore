//! Versioned packet-ID catalogs extracted from authenticated native reports.
//!
//! The report files are the `--reports` `packets.json` output from the exact
//! server JAR pinned by [`ProtocolVersion`]. Numeric protocol IDs alone never
//! prove wire compatibility: codecs must be validated separately against native
//! captures (see [`crate::protocol_26_3`]).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;
use sha2::{Digest, Sha256};

/// SHA-256 of `data/packets_26_2.json`.
pub const PACKETS_26_2_SHA256: &str =
    "02ab88951f242b28cc91e77c9f05815982b155ce8ab8b93af54aab48f4d4cb57";
/// SHA-256 of `data/packets_26_3.json`.
pub const PACKETS_26_3_SHA256: &str =
    "2f0486311f18b7d3ec232028f3bff82c657d2f0240d2d65a3df40408db926886";
const PACKETS_26_2: &str = include_str!("../data/packets_26_2.json");
const PACKETS_26_3: &str = include_str!("../data/packets_26_3.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProtocolVersion {
    V26_2,
    V26_3,
}

impl ProtocolVersion {
    pub const ALL: [Self; 2] = [Self::V26_2, Self::V26_3];

    pub const fn protocol_id(self) -> i32 {
        match self {
            Self::V26_2 => 776,
            Self::V26_3 => 777,
        }
    }

    pub const fn minecraft(self) -> &'static str {
        match self {
            Self::V26_2 => "26.2",
            Self::V26_3 => "26.3",
        }
    }

    pub const fn data_version(self) -> i32 {
        match self {
            Self::V26_2 => 4903,
            Self::V26_3 => 5023,
        }
    }

    pub const fn jar_sha256(self) -> &'static str {
        match self {
            Self::V26_2 => "183c0499c5f855570ee487dd38e141a53f0121f83a0b07a3bac2d8b6698823e8",
            Self::V26_3 => "a362163eec5d1612d520772bc16e5b39c09e3b234fdc045f56bf544284ee8ae6",
        }
    }

    pub const fn report_sha256(self) -> &'static str {
        match self {
            Self::V26_2 => PACKETS_26_2_SHA256,
            Self::V26_3 => PACKETS_26_3_SHA256,
        }
    }

    pub fn from_protocol_id(protocol: i32) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|version| version.protocol_id() == protocol)
    }

    pub fn catalog(self) -> &'static PacketCatalog {
        match self {
            Self::V26_2 => {
                static CATALOG: OnceLock<PacketCatalog> = OnceLock::new();
                CATALOG.get_or_init(|| PacketCatalog::load(self, PACKETS_26_2))
            }
            Self::V26_3 => {
                static CATALOG: OnceLock<PacketCatalog> = OnceLock::new();
                CATALOG.get_or_init(|| PacketCatalog::load(self, PACKETS_26_3))
            }
        }
    }

    /// Typed IDs for every packet BCore's codecs reference.
    pub fn ids(self) -> &'static WireIds {
        match self {
            Self::V26_2 => {
                static IDS: OnceLock<WireIds> = OnceLock::new();
                IDS.get_or_init(|| WireIds::from_catalog(self.catalog()))
            }
            Self::V26_3 => {
                static IDS: OnceLock<WireIds> = OnceLock::new();
                IDS.get_or_init(|| WireIds::from_catalog(self.catalog()))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PacketState {
    Handshake,
    Status,
    Login,
    Configuration,
    Play,
}

impl PacketState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Handshake => "handshake",
            Self::Status => "status",
            Self::Login => "login",
            Self::Configuration => "configuration",
            Self::Play => "play",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Direction {
    Clientbound,
    Serverbound,
}

impl Direction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Clientbound => "clientbound",
            Self::Serverbound => "serverbound",
        }
    }
}

#[derive(Debug, Deserialize)]
struct RawPacket {
    protocol_id: i32,
}

type RawDirection = BTreeMap<String, RawPacket>;

#[derive(Debug, Default, Deserialize)]
struct RawState {
    #[serde(default)]
    clientbound: RawDirection,
    #[serde(default)]
    serverbound: RawDirection,
}

#[derive(Debug, Deserialize)]
struct RawReport {
    handshake: RawState,
    status: RawState,
    login: RawState,
    configuration: RawState,
    play: RawState,
}

impl RawState {
    fn direction(&self, direction: Direction) -> &RawDirection {
        match direction {
            Direction::Clientbound => &self.clientbound,
            Direction::Serverbound => &self.serverbound,
        }
    }
}

/// Complete clientbound/serverbound packet inventory for one protocol version.
#[derive(Debug)]
pub struct PacketCatalog {
    version: ProtocolVersion,
    ids: BTreeMap<(PacketState, Direction, String), i32>,
    names: BTreeMap<(PacketState, Direction, i32), String>,
    counts: BTreeMap<(PacketState, Direction), usize>,
}

impl PacketCatalog {
    fn load(version: ProtocolVersion, source: &str) -> Self {
        let fingerprint: [u8; 32] = Sha256::digest(source.as_bytes()).into();
        let expected = version.report_sha256();
        assert_eq!(
            hex(&fingerprint),
            expected,
            "{} packet catalog SHA-256 differs from the pinned native report",
            version.minecraft()
        );
        let report: RawReport =
            serde_json::from_str(source).expect("native packet report is valid JSON");
        let states = [
            (PacketState::Handshake, &report.handshake),
            (PacketState::Status, &report.status),
            (PacketState::Login, &report.login),
            (PacketState::Configuration, &report.configuration),
            (PacketState::Play, &report.play),
        ];
        let mut ids = BTreeMap::new();
        let mut names = BTreeMap::new();
        let mut counts = BTreeMap::new();
        for (state, raw) in states {
            for direction in [Direction::Clientbound, Direction::Serverbound] {
                let packets = raw.direction(direction);
                let mut sorted: Vec<(i32, &str)> = packets
                    .iter()
                    .map(|(name, packet)| (packet.protocol_id, name.as_str()))
                    .collect();
                sorted.sort_unstable();
                for (index, (id, name)) in sorted.iter().enumerate() {
                    assert_eq!(
                        *id as usize,
                        index,
                        "{} {}:{} packet IDs are not contiguous at {name}",
                        version.minecraft(),
                        state.as_str(),
                        direction.as_str()
                    );
                    let key = (state, direction, (*name).to_owned());
                    assert!(
                        ids.insert(key, *id).is_none(),
                        "duplicate packet name {name}"
                    );
                    let reverse = (state, direction, *id);
                    assert!(
                        names.insert(reverse, (*name).to_owned()).is_none(),
                        "duplicate packet ID {id}"
                    );
                }
                counts.insert((state, direction), sorted.len());
            }
        }
        let total: usize = counts.values().sum();
        let expected_total = match version {
            ProtocolVersion::V26_2 => 256,
            ProtocolVersion::V26_3 => 260,
        };
        assert_eq!(
            total,
            expected_total,
            "{} packet catalog entry count differs",
            version.minecraft()
        );
        Self {
            version,
            ids,
            names,
            counts,
        }
    }

    pub const fn version(&self) -> ProtocolVersion {
        self.version
    }

    /// Total number of packets across all states and directions.
    pub fn len(&self) -> usize {
        self.counts.values().sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn packet_count(&self, state: PacketState, direction: Direction) -> usize {
        self.counts.get(&(state, direction)).copied().unwrap_or(0)
    }

    /// Look up a native packet ID by report name (`minecraft:...`).
    pub fn id(&self, state: PacketState, direction: Direction, name: &str) -> Option<i32> {
        let key = (state, direction, name.to_owned());
        self.ids.get(&key).copied()
    }

    /// Look up the native report name by packet ID.
    pub fn name(&self, state: PacketState, direction: Direction, id: i32) -> Option<&str> {
        self.names.get(&(state, direction, id)).map(String::as_str)
    }

    pub fn packet_id(&self, packet: Packet) -> Option<i32> {
        self.id(packet.state(), packet.direction(), packet.native_name())
    }
}

macro_rules! packets {
    ($($variant:ident => ($state:ident, $direction:ident, $name:literal)),* $(,)?) => {
        /// Packets referenced by BCore codecs, keyed by the official report name.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(usize)]
        pub enum Packet {
            $($variant),*
        }

        impl Packet {
            pub const ALL: &'static [Packet] = &[$(Packet::$variant),*];
            pub const COUNT: usize = Self::ALL.len();

            pub const fn state(self) -> PacketState {
                match self {
                    $(Packet::$variant => PacketState::$state),*
                }
            }

            pub const fn direction(self) -> Direction {
                match self {
                    $(Packet::$variant => Direction::$direction),*
                }
            }

            pub const fn native_name(self) -> &'static str {
                match self {
                    $(Packet::$variant => $name),*
                }
            }

            pub fn optional_id(self, version: ProtocolVersion) -> Option<i32> {
                version.ids().get(self)
            }

            /// ID for packets present in both releases, panicking otherwise.
            pub fn id(self, version: ProtocolVersion) -> i32 {
                self.optional_id(version).unwrap_or_else(|| {
                    panic!(
                        "{} has no {} packet",
                        version.minecraft(),
                        self.native_name()
                    )
                })
            }
        }
    };
}

packets! {
    HandshakeIntention => (Handshake, Serverbound, "minecraft:intention"),
    StatusRequest => (Status, Serverbound, "minecraft:status_request"),
    StatusResponse => (Status, Clientbound, "minecraft:status_response"),
    StatusPingRequest => (Status, Serverbound, "minecraft:ping_request"),
    StatusPongResponse => (Status, Clientbound, "minecraft:pong_response"),
    LoginHello => (Login, Serverbound, "minecraft:hello"),
    LoginDisconnect => (Login, Clientbound, "minecraft:login_disconnect"),
    LoginFinished => (Login, Clientbound, "minecraft:login_finished"),
    LoginAcknowledged => (Login, Serverbound, "minecraft:login_acknowledged"),
    LoginCompression => (Login, Clientbound, "minecraft:login_compression"),
    LoginCookieRequest => (Login, Clientbound, "minecraft:cookie_request"),
    LoginCookieResponse => (Login, Serverbound, "minecraft:cookie_response"),
    ConfigCookieRequest => (Configuration, Clientbound, "minecraft:cookie_request"),
    ConfigCookieResponse => (Configuration, Serverbound, "minecraft:cookie_response"),
    ConfigCustomPayloadClientbound => (Configuration, Clientbound, "minecraft:custom_payload"),
    ConfigCustomPayloadServerbound => (Configuration, Serverbound, "minecraft:custom_payload"),
    ConfigDisconnect => (Configuration, Clientbound, "minecraft:disconnect"),
    ConfigFinishConfigurationClientbound => (Configuration, Clientbound, "minecraft:finish_configuration"),
    ConfigFinishConfigurationServerbound => (Configuration, Serverbound, "minecraft:finish_configuration"),
    ConfigKeepAliveClientbound => (Configuration, Clientbound, "minecraft:keep_alive"),
    ConfigKeepAliveServerbound => (Configuration, Serverbound, "minecraft:keep_alive"),
    ConfigPingClientbound => (Configuration, Clientbound, "minecraft:ping"),
    ConfigPongServerbound => (Configuration, Serverbound, "minecraft:pong"),
    ConfigRegistryData => (Configuration, Clientbound, "minecraft:registry_data"),
    ConfigSelectKnownPacksClientbound => (Configuration, Clientbound, "minecraft:select_known_packs"),
    ConfigSelectKnownPacksServerbound => (Configuration, Serverbound, "minecraft:select_known_packs"),
    ConfigUpdateTags => (Configuration, Clientbound, "minecraft:update_tags"),
    ConfigUpdateEnabledFeatures => (Configuration, Clientbound, "minecraft:update_enabled_features"),
    ConfigStoreCookie => (Configuration, Clientbound, "minecraft:store_cookie"),
    ConfigTransfer => (Configuration, Clientbound, "minecraft:transfer"),
    ConfigResetChat => (Configuration, Clientbound, "minecraft:reset_chat"),
    ConfigResourcePackPop => (Configuration, Clientbound, "minecraft:resource_pack_pop"),
    ConfigResourcePackPush => (Configuration, Clientbound, "minecraft:resource_pack_push"),
    ConfigResourcePackServerbound => (Configuration, Serverbound, "minecraft:resource_pack"),
    ConfigCustomReportDetails => (Configuration, Clientbound, "minecraft:custom_report_details"),
    ConfigServerLinks => (Configuration, Clientbound, "minecraft:server_links"),
    ConfigClearDialog => (Configuration, Clientbound, "minecraft:clear_dialog"),
    ConfigShowDialog => (Configuration, Clientbound, "minecraft:show_dialog"),
    ConfigCodeOfConduct => (Configuration, Clientbound, "minecraft:code_of_conduct"),
    ConfigPostEffects => (Configuration, Clientbound, "minecraft:post_effects"),
    ConfigClientInformation => (Configuration, Serverbound, "minecraft:client_information"),
    ConfigCustomClickAction => (Configuration, Serverbound, "minecraft:custom_click_action"),
    ConfigAcceptCodeOfConduct => (Configuration, Serverbound, "minecraft:accept_code_of_conduct"),
    PlayLogin => (Play, Clientbound, "minecraft:login"),
    PlayDisconnect => (Play, Clientbound, "minecraft:disconnect"),
    PlayKeepAliveClientbound => (Play, Clientbound, "minecraft:keep_alive"),
    PlayKeepAliveServerbound => (Play, Serverbound, "minecraft:keep_alive"),
    PlayChunkBatchStart => (Play, Clientbound, "minecraft:chunk_batch_start"),
    PlayChunkBatchFinished => (Play, Clientbound, "minecraft:chunk_batch_finished"),
    PlayChunkBatchReceived => (Play, Serverbound, "minecraft:chunk_batch_received"),
    PlayForgetLevelChunk => (Play, Clientbound, "minecraft:forget_level_chunk"),
    PlayLevelChunkWithLight => (Play, Clientbound, "minecraft:level_chunk_with_light"),
    PlayPongResponse => (Play, Clientbound, "minecraft:pong_response"),
    PlayPingRequest => (Play, Serverbound, "minecraft:ping_request"),
    PlayPongServerbound => (Play, Serverbound, "minecraft:pong"),
    PlaySetChunkCacheCenter => (Play, Clientbound, "minecraft:set_chunk_cache_center"),
    PlayPlayerPosition => (Play, Clientbound, "minecraft:player_position"),
    PlayPlayerInfoUpdate => (Play, Clientbound, "minecraft:player_info_update"),
    PlayPlayerAbilities => (Play, Clientbound, "minecraft:player_abilities"),
    PlayGameEvent => (Play, Clientbound, "minecraft:game_event"),
    PlaySetHealth => (Play, Clientbound, "minecraft:set_health"),
    PlaySetExperience => (Play, Clientbound, "minecraft:set_experience"),
    PlayChangeDifficulty => (Play, Clientbound, "minecraft:change_difficulty"),
    PlayDamageEvent => (Play, Clientbound, "minecraft:damage_event"),
    PlayHurtAnimation => (Play, Clientbound, "minecraft:hurt_animation"),
    PlayUpdateMobEffect => (Play, Clientbound, "minecraft:update_mob_effect"),
    PlayRemoveMobEffect => (Play, Clientbound, "minecraft:remove_mob_effect"),
    PlaySetTime => (Play, Clientbound, "minecraft:set_time"),
    PlaySystemChat => (Play, Clientbound, "minecraft:system_chat"),
    PlayPlayerChat => (Play, Clientbound, "minecraft:player_chat"),
    PlayDisguisedChat => (Play, Clientbound, "minecraft:disguised_chat"),
    PlayCommands => (Play, Clientbound, "minecraft:commands"),
    PlayAddEntity => (Play, Clientbound, "minecraft:add_entity"),
    PlaySetEntityData => (Play, Clientbound, "minecraft:set_entity_data"),
    PlaySetEntityMotion => (Play, Clientbound, "minecraft:set_entity_motion"),
    PlayRemoveEntities => (Play, Clientbound, "minecraft:remove_entities"),
    PlayTeleportEntity => (Play, Clientbound, "minecraft:teleport_entity"),
    PlayUpdateAttributes => (Play, Clientbound, "minecraft:update_attributes"),
    PlaySetEquipment => (Play, Clientbound, "minecraft:set_equipment"),
    PlayEntityEvent => (Play, Clientbound, "minecraft:entity_event"),
    PlayLightUpdate => (Play, Clientbound, "minecraft:light_update"),
    PlayLevelEvent => (Play, Clientbound, "minecraft:level_event"),
    PlayBlockEvent => (Play, Clientbound, "minecraft:block_event"),
    PlaySound => (Play, Clientbound, "minecraft:sound"),
    PlayLevelParticles => (Play, Clientbound, "minecraft:level_particles"),
    PlayTakeItemEntity => (Play, Clientbound, "minecraft:take_item_entity"),
    PlayContainerSetSlot => (Play, Clientbound, "minecraft:container_set_slot"),
    PlayContainerSetContent => (Play, Clientbound, "minecraft:container_set_content"),
    PlayOpenScreen => (Play, Clientbound, "minecraft:open_screen"),
    PlayContainerCloseClientbound => (Play, Clientbound, "minecraft:container_close"),
    PlaySetCursorItem => (Play, Clientbound, "minecraft:set_cursor_item"),
    PlaySetHeldSlot => (Play, Clientbound, "minecraft:set_held_slot"),
    PlayRespawn => (Play, Clientbound, "minecraft:respawn"),
    PlayPlayerCombatKill => (Play, Clientbound, "minecraft:player_combat_kill"),
    PlayBlockChangedAck => (Play, Clientbound, "minecraft:block_changed_ack"),
    PlayBlockUpdate => (Play, Clientbound, "minecraft:block_update"),
    PlaySetPlayerInventory => (Play, Clientbound, "minecraft:set_player_inventory"),
    PlayUpdateRecipes => (Play, Clientbound, "minecraft:update_recipes"),
    PlayAcceptTeleportation => (Play, Serverbound, "minecraft:accept_teleportation"),
    PlayMovePlayerPos => (Play, Serverbound, "minecraft:move_player_pos"),
    PlayMovePlayerPosRot => (Play, Serverbound, "minecraft:move_player_pos_rot"),
    PlayMovePlayerRot => (Play, Serverbound, "minecraft:move_player_rot"),
    PlayMovePlayerStatus => (Play, Serverbound, "minecraft:move_player_status_only"),
    PlayPlayerCommand => (Play, Serverbound, "minecraft:player_command"),
    PlayPlayerInput => (Play, Serverbound, "minecraft:player_input"),
    PlayPlayerLoaded => (Play, Serverbound, "minecraft:player_loaded"),
    PlayChangeGameMode => (Play, Serverbound, "minecraft:change_game_mode"),
    PlayChatCommand => (Play, Serverbound, "minecraft:chat_command"),
    PlayChatCommandSigned => (Play, Serverbound, "minecraft:chat_command_signed"),
    PlayChat => (Play, Serverbound, "minecraft:chat"),
    PlayChatSessionUpdate => (Play, Serverbound, "minecraft:chat_session_update"),
    PlayChatAck => (Play, Serverbound, "minecraft:chat_ack"),
    PlayPlayerAction => (Play, Serverbound, "minecraft:player_action"),
    PlaySetCarriedItem => (Play, Serverbound, "minecraft:set_carried_item"),
    PlaySetCreativeModeSlot => (Play, Serverbound, "minecraft:set_creative_mode_slot"),
    PlayContainerClick => (Play, Serverbound, "minecraft:container_click"),
    PlayContainerClose => (Play, Serverbound, "minecraft:container_close"),
    PlayClientCommand => (Play, Serverbound, "minecraft:client_command"),
    PlayUseItemOn => (Play, Serverbound, "minecraft:use_item_on"),
    PlayUseItem => (Play, Serverbound, "minecraft:use_item"),
}

/// Typed IDs for [`Packet`] under one protocol version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireIds {
    values: [Option<i32>; Packet::COUNT],
}

impl WireIds {
    fn from_catalog(catalog: &PacketCatalog) -> Self {
        let mut values = [None; Packet::COUNT];
        for packet in Packet::ALL {
            values[*packet as usize] = catalog.packet_id(*packet);
        }
        Self { values }
    }

    pub fn get(&self, packet: Packet) -> Option<i32> {
        self.values[packet as usize]
    }
}

/// All packets whose ID changed (or whose schema must be revalidated) between
/// the two authenticated reports. Returned as `(state, direction, name, before,
/// after)` sorted deterministically; an entry with `None` is an added/removed
/// packet.
pub fn id_changes(
    before: ProtocolVersion,
    after: ProtocolVersion,
) -> Vec<(PacketState, Direction, String, Option<i32>, Option<i32>)> {
    let old = before.catalog();
    let new = after.catalog();
    let mut keys: BTreeMap<(PacketState, Direction, String), (Option<i32>, Option<i32>)> =
        BTreeMap::new();
    for state in [
        PacketState::Handshake,
        PacketState::Status,
        PacketState::Login,
        PacketState::Configuration,
        PacketState::Play,
    ] {
        for direction in [Direction::Clientbound, Direction::Serverbound] {
            for (key, id) in &old.ids {
                if key.0 == state && key.1 == direction {
                    keys.entry(key.clone()).or_default().0 = Some(*id);
                }
            }
            for (key, id) in &new.ids {
                if key.0 == state && key.1 == direction {
                    keys.entry(key.clone()).or_default().1 = Some(*id);
                }
            }
        }
    }
    keys.into_iter()
        .filter_map(|((state, direction, name), (old, new))| {
            (old != new).then_some((state, direction, name, old, new))
        })
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(out, "{byte:02x}").expect("writing to String cannot fail");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogs_match_pinned_native_reports_and_contiguous_ids() {
        assert_eq!(ProtocolVersion::V26_2.catalog().len(), 256);
        assert_eq!(ProtocolVersion::V26_3.catalog().len(), 260);
        for version in ProtocolVersion::ALL {
            let catalog = version.catalog();
            assert_eq!(catalog.version(), version);
            assert_eq!(
                catalog.packet_count(PacketState::Handshake, Direction::Serverbound),
                1
            );
            assert_eq!(
                catalog.packet_count(PacketState::Handshake, Direction::Clientbound),
                0
            );
            for state in [
                PacketState::Handshake,
                PacketState::Status,
                PacketState::Login,
                PacketState::Configuration,
                PacketState::Play,
            ] {
                for direction in [Direction::Clientbound, Direction::Serverbound] {
                    let count = catalog.packet_count(state, direction);
                    for id in 0..count as i32 {
                        let name = catalog.name(state, direction, id).expect("contiguous name");
                        assert_eq!(catalog.id(state, direction, name), Some(id));
                    }
                    assert_eq!(catalog.name(state, direction, count as i32), None);
                }
            }
            assert_eq!(
                catalog.id(
                    PacketState::Play,
                    Direction::Clientbound,
                    "minecraft:no_such_packet"
                ),
                None
            );
        }
    }

    #[test]
    fn audited_packet_id_diff_is_137_and_matches_the_families_bcore_uses() {
        let changes = id_changes(ProtocolVersion::V26_2, ProtocolVersion::V26_3);
        assert_eq!(changes.len(), 137);
        assert!(changes
            .iter()
            .any(|(state, direction, name, before, after)| {
                *state == PacketState::Configuration
                    && *direction == Direction::Clientbound
                    && name == "minecraft:select_known_packs"
                    && *before == Some(14)
                    && *after == Some(15)
            }));
        assert!(changes
            .iter()
            .any(|(state, direction, name, before, after)| {
                *state == PacketState::Play
                    && *direction == Direction::Clientbound
                    && name == "minecraft:login"
                    && *before == Some(49)
                    && *after == Some(50)
            }));
        assert!(changes
            .iter()
            .any(|(state, direction, name, before, after)| {
                *state == PacketState::Play
                    && *direction == Direction::Clientbound
                    && name == "minecraft:level_chunk_with_light"
                    && *before == Some(45)
                    && *after == Some(46)
            }));
        assert!(changes
            .iter()
            .any(|(state, direction, name, before, after)| {
                *state == PacketState::Play
                    && *direction == Direction::Serverbound
                    && name == "minecraft:punch"
                    && *before == None
                    && *after == Some(46)
            }));
    }

    #[test]
    fn typed_wire_ids_match_native_catalog_and_legacy_26_2_constants() {
        let old = ProtocolVersion::V26_2.ids();
        let new = ProtocolVersion::V26_3.ids();
        let legacy = [
            (Packet::HandshakeIntention, 0x00),
            (Packet::StatusRequest, 0x00),
            (Packet::StatusResponse, 0x00),
            (Packet::StatusPingRequest, 0x01),
            (Packet::StatusPongResponse, 0x01),
            (Packet::LoginHello, 0x00),
            (Packet::LoginDisconnect, 0x00),
            (Packet::LoginFinished, 0x02),
            (Packet::LoginAcknowledged, 0x03),
            (Packet::ConfigSelectKnownPacksClientbound, 0x0e),
            (Packet::ConfigSelectKnownPacksServerbound, 0x07),
            (Packet::ConfigFinishConfigurationClientbound, 0x03),
            (Packet::ConfigRegistryData, 0x07),
            (Packet::PlayLogin, 0x31),
            (Packet::PlayPlayerPosition, 0x48),
            (Packet::PlayPlayerInfoUpdate, 0x46),
            (Packet::PlayKeepAliveClientbound, 0x2c),
            (Packet::PlayDisconnect, 0x20),
            (Packet::PlayUpdateRecipes, 0x85),
            (Packet::PlayChunkBatchStart, 0x0c),
            (Packet::PlayChunkBatchFinished, 0x0b),
            (Packet::PlayForgetLevelChunk, 0x25),
            (Packet::PlayLevelChunkWithLight, 0x2d),
            (Packet::PlayPongResponse, 0x3e),
            (Packet::PlaySetChunkCacheCenter, 0x5e),
            (Packet::PlayGameEvent, 0x26),
            (Packet::PlayPlayerAbilities, 0x40),
            (Packet::PlaySetHealth, 0x68),
            (Packet::PlaySetTime, 0x71),
            (Packet::PlaySystemChat, 0x79),
            (Packet::PlayPlayerChat, 0x41),
            (Packet::PlayDisguisedChat, 0x21),
            (Packet::PlayCommands, 0x10),
            (Packet::PlayAddEntity, 0x01),
            (Packet::PlaySetEntityData, 0x63),
            (Packet::PlaySetEntityMotion, 0x65),
            (Packet::PlayRemoveEntities, 0x4d),
            (Packet::PlayTeleportEntity, 0x7d),
            (Packet::PlayUpdateAttributes, 0x83),
            (Packet::PlaySetEquipment, 0x66),
            (Packet::PlayEntityEvent, 0x22),
            (Packet::PlayLightUpdate, 0x30),
            (Packet::PlayBlockChangedAck, 0x04),
            (Packet::PlayBlockUpdate, 0x08),
            (Packet::PlaySetPlayerInventory, 0x6c),
            (Packet::PlayAcceptTeleportation, 0x00),
            (Packet::PlayMovePlayerPos, 0x1e),
            (Packet::PlayMovePlayerPosRot, 0x1f),
            (Packet::PlayMovePlayerRot, 0x20),
            (Packet::PlayChunkBatchReceived, 0x0b),
            (Packet::PlayKeepAliveServerbound, 0x1c),
            (Packet::PlayPingRequest, 0x26),
            (Packet::PlayPlayerLoaded, 0x2c),
            (Packet::PlayChangeGameMode, 0x05),
            (Packet::PlayChatCommand, 0x07),
            (Packet::PlayChatCommandSigned, 0x08),
            (Packet::PlayChat, 0x09),
            (Packet::PlayChatSessionUpdate, 0x0a),
            (Packet::PlayChatAck, 0x06),
            (Packet::PlayPlayerAction, 41),
            (Packet::PlaySetCarriedItem, 53),
            (Packet::PlaySetCreativeModeSlot, 56),
            (Packet::PlayUseItemOn, 66),
        ];
        for (packet, id) in legacy {
            assert_eq!(old.get(packet), Some(id), "legacy 26.2 ID for {packet:?}");
        }
        assert_eq!(old.get(Packet::ConfigPostEffects), None);
        assert_eq!(new.get(Packet::ConfigPostEffects), Some(10));
        // 26.3 typed IDs that must not silently inherit the 26.2 values.
        let expected_26_3 = [
            (Packet::ConfigSelectKnownPacksClientbound, 15),
            (Packet::ConfigSelectKnownPacksServerbound, 7),
            (Packet::ConfigFinishConfigurationClientbound, 3),
            (Packet::ConfigRegistryData, 7),
            (Packet::PlayLogin, 50),
            (Packet::PlayPlayerPosition, 73),
            (Packet::PlayPlayerInfoUpdate, 71),
            (Packet::PlayKeepAliveClientbound, 45),
            (Packet::PlayDisconnect, 32),
            (Packet::PlayUpdateRecipes, 136),
            (Packet::PlayForgetLevelChunk, 38),
            (Packet::PlayLevelChunkWithLight, 46),
            (Packet::PlayPongResponse, 63),
            (Packet::PlaySetChunkCacheCenter, 96),
            (Packet::PlayGameEvent, 39),
            (Packet::PlayPlayerAbilities, 65),
            (Packet::PlaySetHealth, 106),
            (Packet::PlaySetTime, 115),
            (Packet::PlaySystemChat, 124),
            (Packet::PlayPlayerChat, 66),
            (Packet::PlayDisguisedChat, 33),
            (Packet::PlayTeleportEntity, 128),
            (Packet::PlayUpdateAttributes, 134),
            (Packet::PlaySetEquipment, 104),
            (Packet::PlayLightUpdate, 49),
            (Packet::PlaySetPlayerInventory, 110),
            (Packet::PlaySetCarriedItem, 54),
            (Packet::PlaySetCreativeModeSlot, 57),
            (Packet::PlayAcceptTeleportation, 0),
            (Packet::PlayChunkBatchReceived, 11),
            (Packet::PlayKeepAliveServerbound, 28),
            (Packet::PlayPlayerLoaded, 44),
            (Packet::PlayChat, 9),
            (Packet::PlayChatAck, 6),
        ];
        for (packet, id) in expected_26_3 {
            assert_eq!(new.get(packet), Some(id), "26.3 ID for {packet:?}");
        }
        for version in ProtocolVersion::ALL {
            let ids = version.ids();
            let catalog = version.catalog();
            for packet in Packet::ALL {
                assert_eq!(ids.get(*packet), catalog.packet_id(*packet));
            }
        }
        assert_eq!(
            ProtocolVersion::from_protocol_id(776),
            Some(ProtocolVersion::V26_2)
        );
        assert_eq!(
            ProtocolVersion::from_protocol_id(777),
            Some(ProtocolVersion::V26_3)
        );
        assert_eq!(ProtocolVersion::from_protocol_id(775), None);
    }
}
