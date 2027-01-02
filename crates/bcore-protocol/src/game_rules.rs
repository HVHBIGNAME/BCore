//! Rules enabled by the vanilla feature set in both supported releases.
//! Names are stable on disk. Only the private in-memory array uses ordinals.
mod command;
mod persistence;
mod runtime;
#[cfg(test)]
pub(crate) mod tests;
mod weather;

pub use command::RuleCommand;
pub(crate) use runtime::{LiveSettings, LoginRules, SettingsSnapshot};
pub use weather::WeatherCommand;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spec {
    Bool(bool),
    Int(i32, i32, i32),
}

use Spec::{Bool, Int};

macro_rules! registry {
    ($($rule:ident => $name:literal: $spec:expr),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        #[repr(u8)]
        pub(crate) enum Rule { $($rule),* }

        impl Rule {
            pub(crate) const ALL: &'static [Self] = &[$(Self::$rule),*];

            pub(crate) const fn name(self) -> &'static str {
                match self { $(Self::$rule => $name),* }
            }

            pub(crate) const fn key(self) -> &'static str {
                match self { $(Self::$rule => concat!("minecraft:", $name)),* }
            }

            pub(crate) const fn spec(self) -> Spec {
                match self { $(Self::$rule => $spec),* }
            }

            fn parse(name: &str) -> Option<Self> {
                match name.strip_prefix("minecraft:").unwrap_or(name) {
                    $($name => Some(Self::$rule),)*
                    _ => None,
                }
            }
        }
    };
}

registry! {
    AdvanceTime => "advance_time": Bool(true),
    AdvanceWeather => "advance_weather": Bool(true),
    AllowEnteringNetherUsingPortals => "allow_entering_nether_using_portals": Bool(true),
    BlockDrops => "block_drops": Bool(true),
    BlockExplosionDropDecay => "block_explosion_drop_decay": Bool(true),
    CommandBlockOutput => "command_block_output": Bool(true),
    CommandBlocksWork => "command_blocks_work": Bool(true),
    DrowningDamage => "drowning_damage": Bool(true),
    ElytraMovementCheck => "elytra_movement_check": Bool(true),
    EnderPearlsVanishOnDeath => "ender_pearls_vanish_on_death": Bool(true),
    EntityDrops => "entity_drops": Bool(true),
    FallDamage => "fall_damage": Bool(true),
    FireDamage => "fire_damage": Bool(true),
    FireSpreadRadiusAroundPlayer => "fire_spread_radius_around_player": Int(128, -1, i32::MAX),
    ForgiveDeadPlayers => "forgive_dead_players": Bool(true),
    FreezeDamage => "freeze_damage": Bool(true),
    GlobalSoundEvents => "global_sound_events": Bool(true),
    ImmediateRespawn => "immediate_respawn": Bool(false),
    KeepInventory => "keep_inventory": Bool(false),
    LavaSourceConversion => "lava_source_conversion": Bool(false),
    LimitedCrafting => "limited_crafting": Bool(false),
    LocatorBar => "locator_bar": Bool(true),
    LogAdminCommands => "log_admin_commands": Bool(true),
    MaxBlockModifications => "max_block_modifications": Int(32768, 1, i32::MAX),
    MaxCommandForks => "max_command_forks": Int(65536, 0, i32::MAX),
    MaxCommandSequenceLength => "max_command_sequence_length": Int(65536, 0, i32::MAX),
    MaxEntityCramming => "max_entity_cramming": Int(24, 0, i32::MAX),
    MaxSnowAccumulationHeight => "max_snow_accumulation_height": Int(1, 0, 8),
    MobDrops => "mob_drops": Bool(true),
    MobExplosionDropDecay => "mob_explosion_drop_decay": Bool(true),
    MobGriefing => "mob_griefing": Bool(true),
    NaturalHealthRegeneration => "natural_health_regeneration": Bool(true),
    PlayerMovementCheck => "player_movement_check": Bool(true),
    PlayersNetherPortalCreativeDelay => "players_nether_portal_creative_delay": Int(0, 0, i32::MAX),
    PlayersNetherPortalDefaultDelay => "players_nether_portal_default_delay": Int(80, 0, i32::MAX),
    PlayersSleepingPercentage => "players_sleeping_percentage": Int(100, 0, i32::MAX),
    ProjectilesCanBreakBlocks => "projectiles_can_break_blocks": Bool(true),
    Pvp => "pvp": Bool(true),
    Raids => "raids": Bool(true),
    RandomTickSpeed => "random_tick_speed": Int(3, 0, i32::MAX),
    ReducedDebugInfo => "reduced_debug_info": Bool(false),
    RespawnRadius => "respawn_radius": Int(10, 0, i32::MAX),
    SendCommandFeedback => "send_command_feedback": Bool(true),
    ShowAdvancementMessages => "show_advancement_messages": Bool(true),
    ShowDeathMessages => "show_death_messages": Bool(true),
    SpawnMobs => "spawn_mobs": Bool(true),
    SpawnMonsters => "spawn_monsters": Bool(true),
    SpawnPatrols => "spawn_patrols": Bool(true),
    SpawnPhantoms => "spawn_phantoms": Bool(true),
    SpawnWanderingTraders => "spawn_wandering_traders": Bool(true),
    SpawnWardens => "spawn_wardens": Bool(true),
    SpawnerBlocksWork => "spawner_blocks_work": Bool(true),
    SpectatorsGenerateChunks => "spectators_generate_chunks": Bool(true),
    SpreadVines => "spread_vines": Bool(true),
    TntExplodes => "tnt_explodes": Bool(true),
    TntExplosionDropDecay => "tnt_explosion_drop_decay": Bool(false),
    UniversalAnger => "universal_anger": Bool(false),
    WaterSourceConversion => "water_source_conversion": Bool(true),
}

impl Spec {
    fn initial(self) -> i32 {
        match self {
            Bool(value) => i32::from(value),
            Int(value, ..) => value,
        }
    }

    fn accepts(self, value: i32) -> bool {
        match self {
            Bool(_) => matches!(value, 0 | 1),
            Int(_, min, max) => (min..=max).contains(&value),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Values([i32; Rule::ALL.len()]);

impl Default for Values {
    fn default() -> Self {
        Self(std::array::from_fn(|i| Rule::ALL[i].spec().initial()))
    }
}

impl Values {
    fn get(&self, rule: Rule) -> i32 {
        self.0[rule as usize]
    }

    fn enabled(&self, rule: Rule) -> bool {
        debug_assert!(matches!(rule.spec(), Bool(_)));
        self.get(rule) == 1
    }

    fn set(&mut self, rule: Rule, value: i32) {
        debug_assert!(rule.spec().accepts(value));
        self.0[rule as usize] = value;
    }
}
