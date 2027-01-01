# 26.3 migration tools

The default server target is **26.3 / 777**. These tools stage genuine 26.3
data separately from the opt-in 26.2 runtime.
They never rename 26.2 fixtures or rewrite player worlds.

Run native work through `scripts/run_generation_check.py`. Outputs must be new
paths under `target/`; failed attempts remain available for inspection.

```powershell
python -B scripts/run_generation_check.py prepare-26_3 -- python -B scripts/migration-26.3/prepare.py --output target/prepare-26_3 --restore-java
python -B scripts/run_generation_check.py core-26_3 -- python -B scripts/migration-26.3/core.py --preparation target/prepare-26_3/results.json --output target/core-26_3
python -B scripts/run_generation_check.py core-26_2 -- python -B scripts/migration-26.3/core.py --preparation target/prepare-26_3/results.json --version 26.2 --output target/core-26_2
python -B scripts/run_generation_check.py project-26_3 -- python -B scripts/migration-26.3/project.py --preparation target/prepare-26_3/results.json --core target/core-26_3 --output target/project-26_3
python -B scripts/run_generation_check.py audit-26_3 -- python -B scripts/migration-26.3/audit.py --preparation target/prepare-26_3/results.json --before target/core-26_2 --after target/core-26_3 --projection target/project-26_3 --output target/audit-26_3.json
python -B scripts/run_generation_check.py chunk-graph-26_3 -- python -B scripts/migration-26.3/run_chunk_graph_reference.py --preparation target/prepare-26_3/results.json --output target/chunk_graph_26_3.json
python -B scripts/run_generation_check.py gameplay-26_3 -- python -B scripts/migration-26.3/run_gameplay_reference.py --preparation target/prepare-26_3/results.json --output target/gameplay-26_3
python -B scripts/run_generation_check.py light-catalog-26_3 -- python -B scripts/migration-26.3/run_light_catalog_reference.py --preparation target/prepare-26_3/results.json --output target/lighting_catalog_26_3.json
python -B scripts/run_generation_check.py poplar-26_3 -- python -B scripts/migration-26.3/run_poplar_reference.py --preparation target/prepare-26_3/results.json --output target/poplar_26_3.json
python -B scripts/run_generation_check.py survival-26_3 -- python -B scripts/migration-26.3/run_survival_reference.py --preparation target/prepare-26_3/results.json --output target/survival_26_3.json
python -B scripts/run_generation_check.py game-rules-26_3 -- python -B scripts/migration-26.3/run_game_rule_reference.py --preparation target/prepare-26_3/results.json --output target/game_rules_26_3.json
python -B scripts/run_generation_check.py environment-26_3 -- python -B scripts/migration-26.3/run_environment_reference.py --preparation target/prepare-26_3/results.json --output target/environment_26_3.json
python -B scripts/run_generation_check.py chest-menu-26_3 -- python -B scripts/migration-26.3/run_chest_reference.py --preparation target/prepare-26_3/results.json --output target/chest_menu_26_3.json
python -B scripts/run_generation_check.py chest-loot-26_3 -- python -B scripts/migration-26.3/run_chest_loot_reference.py --preparation target/prepare-26_3/results.json --output target/chest_loot_26_3.json
python -B scripts/run_generation_check.py player-data-26_3 -- python -B scripts/migration-26.3/run_player_data_reference.py --preparation target/prepare-26_3/results.json --output target/player_data_26_3.json
python -B scripts/run_generation_check.py double-chest-26_3 -- python -B scripts/migration-26.3/run_double_chest_reference.py --preparation target/prepare-26_3/results.json --output target/double_chest_26_3.json
python -B scripts/run_generation_check.py item-drop-26_3 -- python -B scripts/migration-26.3/run_item_drop_reference.py --preparation target/prepare-26_3/results.json --output target/item_drop_26_3.json
python -B scripts/run_generation_check.py item-damage-26_3 -- python -B scripts/migration-26.3/run_item_damage_reference.py --preparation target/prepare-26_3/results.json --output target/item_damage_26_3.json
python -B scripts/run_generation_check.py player-drop-26_3 -- python -B scripts/migration-26.3/run_player_drop_reference.py --preparation target/prepare-26_3/results.json --output target/player_drop_26_3.json
python -B scripts/run_generation_check.py creative-drop-26_3 -- python -B scripts/migration-26.3/run_creative_drop_reference.py --preparation target/prepare-26_3/results.json --output target/creative_drop_26_3.json
python -B scripts/run_generation_check.py item-flow-26_3 -- python -B scripts/migration-26.3/run_item_flow_reference.py --preparation target/prepare-26_3/results.json --output target/item_flow_26_3.json
python -B scripts/run_generation_check.py item-catalog-26_3 -- python -B scripts/migration-26.3/run_item_catalog_reference.py --preparation target/prepare-26_3/results.json --output target/item_catalog_26_3.json
python -B scripts/run_generation_check.py nested-item-26_3 -- python -B scripts/migration-26.3/run_nested_item_reference.py --preparation target/prepare-26_3/results.json --output target/nested_item_26_3.json
python -B scripts/run_generation_check.py creative-patch-26_3 -- python -B scripts/migration-26.3/run_creative_patch_reference.py --preparation target/prepare-26_3/results.json --output target/creative_patch_26_3.json
python -B scripts/run_generation_check.py chest-edit-26_3 -- python -B scripts/migration-26.3/run_chest_edit_reference.py --preparation target/prepare-26_3/results.json --output target/chest_edit_26_3.json
python -B -m unittest discover -s scripts/migration-26.3 -p 'test_*.py'
```

Reuse a successful preparation for subsequent captures. Libraries shared by both
releases are installed once, addressed by SHA-256. `prepare.py` verifies Mojang's
metadata and bundle SHA-1/size, inner bundle SHA-256 manifests, the pinned inner
server identity, and private-world membership/content before and after.

For the [dashboard browser check](../../docs/control-api.md#browser-check), use a
release BCore binary, Playwright and Chromium. The script creates all worlds in a
new directory under `target/` and tests both protocols without native game JARs.

`core.py` preserves helper sources, commands, logs, native registry output and
datagen reports. The 26.3 loader uses `fullResources()` with `SERVER_DATA` and
`WORLD_REGISTRIES`; `asResourceManager()` is a client-resource view in this release.
The API adaptation was cross-checked against the pinned Tuff worldgen probe and
the native class bytecode. The prior 26.2 helper remains unchanged.

`project.py` cross-checks block identities through two native paths, builds the
complete name/property-based state mapping, and stages Rust constants, registry
and density data. Missing states are explicit; numeric IDs are never used as
cross-version identities. `audit.py` compares native packet-ID inventories.
An unchanged packet ID is **not** evidence of an unchanged codec.

`run_gameplay_reference.py` runs two JVMs per release and requires matching
results. The output contains the versioned JSON files `gameplay_packets_26_3`,
`particles_26_3` and `mining_26_3`. Compare them with `crates/bcore-protocol/data`.
The mining projection covers dry full cubes with the same hardness and tool
requirement in both versions, and deterministic bare-hand drops. Unsupported
loot conditions and unbreakable blocks are omitted.

`run_survival_reference.py` uses the same four-process check for player rules.
The two release tables must agree before sharing `rules` in `survival_26_3.json`.
Each version keeps its own packet names, IDs and payloads. The Java fixture supplies
the level difficulty, default game rules, health storage and movement inputs. It
records damage requests at `hurtServer` and suppresses scoreboard writes. The game
calculates fall damage, food timers, sprint costs, XP transitions and effect ticks.
`travelInAir` runs with no displacement in an empty fixture to isolate the velocity
update. Each release also has its own `landings` array: the probe invokes `fallOn`
and records the distance, multiplier and calculated damage passed through the player.
An empty result means that the block did not request damage. The 26.3 array adds
the shelf mushroom and straw bed.
The packet table includes every `ServerboundPlayerActionPacket.Action` and all
six `use_item_on` directions. `CHANGE_DESTROY_DIRECTION` was inserted after
`START_DESTROY_BLOCK` in 26.3, shifting all seven later actions. Air supply and
environmental damage events also have separate wire samples for both releases.
The food list includes only stackable foods with no remainder, cooldown or extra
consume effect. This probe does not exercise armour, combat cooldowns or networking.

`run_game_rule_reference.py` compares two fresh JVMs per release. It records
the 58 rules enabled by `VANILLA_SET`, integer ranges, both forms of each rule
name, five permission levels and 31 Brigadier commands. The two releases differ
on attempts to set the current value. The fixture captures the raw success
component or `commands.gamerule.not_set` before administrator chat formatting.
It checks two typed NBT maps after codec reload. Compound order varies by JVM;
the comparison preserves names, values and tag types. Clock entries are encoded
in End, Overworld order for stable packet comparisons, with game time fixed at
17,357. `ServerClockManager.tick` advances world clocks independently.

`GameRuleReference` measures player immunity, peaceful regeneration, food timer
changes, block rewards, container contents and the next level RNG draw. The
`deaths` rows call `dropEquipment` directly, then `restoreFrom` with both rule
values. `death_messages` calls `ServerPlayer.die` with an empty combat history,
mob drops and forgiveness disabled, and level zero. This path skips equipment
loss for spectators. The fixture records network sends and chat broadcasts
without live connections, teams or mobs. Compare the output with
`crates/bcore-protocol/data/game_rules_26_3.json`.

`run_environment_reference.py` invokes `EnvironmentReference` twice per release
with the same player fixture. `environment_26_3.json` stores native-order runs
of `isSuffocating` and downward `isFaceSturdy` flags (inclusive last ID, bits 0
and 1). The fluid digest covers one byte each for type, amount and source in that
same order. The 192 height samples per version distinguish body contact from the
26.3 camera surface. A separate 96-case table runs pairs of water, lava, fire
and powder snow contacts through `StepBasedCollector`, grouped into one or two
steps. It records the fire and frost counters immediately after the collector,
before tick cooldowns, and the sum of damage requests before player immunity.
The fixture disallows edits to powder snow. The Rust tests check the ordering,
timers and 14 additional packet payloads per release. The `block_actions` TCP
tests exercise actual damage, metadata, movement corrections and respawn.

`run_chest_reference.py` checks the single chest window against `ChestMenu` in
two fresh JVMs for each version. Compare the result with
`crates/bcore-protocol/data/chest_menu_26_3.json`. Slots 0–26 belong to the
chest, 27–53 to player storage and 54–62 to the hotbar. The fixture includes
19 click snapshots, 105 window IDs, 144 distance checks, ten packet samples
per release and run-length tables for lid obstruction and stack limits.

`run_chest_loot_reference.py` loads both vanilla loot registries. It checks the
26.2 export, normalizes the 26.3 modifier and condition wrappers and compares
the inputs used to select items and enchantments. The probe fills each example
with and without `THIS_ENTITY` at luck +0.0. It also checks two biomes for
`abandoned_mineshaft` and three chest positions with their actual ancient city
seeds. Compare the result with `crates/bcore-worldgen/tests/data/chest_loot_26_3.json`.
The Rust tests compare all 27 slots of 166 fills, typed NBT after reload, and
seven component encodings. The three map tables, two 26.3 camp tables and
unseeded draws are outside the live menu's coverage.

```sh
cargo test --release --locked -p bcore-worldgen --test chest_loot_26_3
cargo test --release --locked -p bcore-protocol --lib chest
cargo test --release --locked -p bcore-protocol --test block_actions -- player::chest:: --test-threads=2
```

`run_player_data_reference.py` checks offline UUIDs, storage directory, game
modes, abilities and the native save/load codecs for food, inventory, equipment
and hidden effects. Two JVMs per version must agree. The Python reader converts
named-root NBT to typed JSON, preserving the widths of numbers, empty lists and
the signed Byte representing amplifier 255. Compare the result with
`crates/bcore-protocol/data/player_data_26_3.json`. The additional `bcore` fields
in a saved profile are covered separately by Rust tests.

```sh
cargo test --release --locked -p bcore-protocol --lib --test block_actions profile:: -- --test-threads=2
cargo test --release --locked -p bcore-protocol --lib nbt::file
```

## Double and trapped chests

`run_double_chest_reference.py` checks `ChestBlock.getContainer`, the menu
provider, the two physical inventories, the 90 visible slots and the native
open/close callbacks. Each release runs twice. Compare the output with
`crates/bcore-worldgen/tests/data/double_chest_26_3.json`.
The two values for each `combinations` case use normal and ignored lid checks,
respectively. Zero means no container. A single inventory has 27 slots; +54
means the clicked block owns the first half and −54 means it owns the second.
The level fixture has no cats. It records requests for scheduled ticks and
neighbor updates without running the simulation. Sound packets use a fixed
sample seed of −42 and the pitch and position observed at the level boundary.

```sh
cargo test --release --locked -p bcore-worldgen --lib generation::chest:: -- --test-threads=2
cargo test --release --locked -p bcore-protocol --lib --test block_actions chest -- --test-threads=2
cargo run --release --locked -p bcore-protocol --example chest_fixture -- manual
```

The example creates a **new** `target/chest-fixture-manual` with 25 flat
columns and checks every saved column. Choose a new suffix for a fresh run.
Use the printed seed, view distance and world path with the 26.3 server on
loopback. After joining, use the printed `tp` commands from the server console
with your player name. The normal chest faces north, the trapped chest south.
Both span X = 15 and 16. Each right half uses the ancient city table, each
left half the dungeon table. The first three rows hold 12 stacks and the next
three hold 18 on first open. The test world supplies the chest blocks directly;
placement, destruction and redstone propagation require separate checks.

## Dropped items

`run_item_drop_reference.py` runs `ItemDropReference` twice per version. Compare
the output with `crates/bcore-protocol/data/item_drop_26_3.json`. The shared
rules include four compressed NBT round trips, 52 merge attempts, 18 tick-order
cases and 11 paths of 90 ticks. Each path records position, velocity, fall
distance, age, delay, ground contact and neighbor searches. Fluid depth and
impulses are measured separately in still water and lava. The bounce table,
264 impact samples and 56 packet bodies are stored separately per version.

```sh
cargo test --release --locked -p bcore-protocol --lib blocks::drops:: -- --test-threads=2
cargo test --release --locked -p bcore-protocol --lib profile::tests::recovery:: -- --test-threads=2
cargo test --release --locked -p bcore-protocol --test block_actions player::chest::drops:: -- --test-threads=2
```

For a manual check, start the flat chest fixture described above. In survival,
use the server console to run `tp <player> 6.5 65 4.5 0 21` and
`give <player> minecraft:bread 13`. Press Q, then Ctrl+Q. Wait for one stack of
13 in `bcore-items.dat`, stop the server, restart it on the saved world and
walk forward. The expected final state is 13 bread in slot 0 and an empty
`Entities` list. Keep this file with the other world files when backing up.

## Player throws and death

Compare `player_drop_26_3.json` and `creative_drop_26_3.json` with the files of
the same names under `crates/bcore-protocol/data/`. Both runners use two fresh
JVMs per version. The player fixture supplies the pose, UUID and random seed.
It records raw double bits for the position and velocity, the pickup delay,
whether `Thrower` is present, and the next random long. It also calls the real
inventory death and vanishing-curse handlers. The 777 fixture acknowledges the
hand animation locally because it has no client connection.

The creative fixture calls the server packet listener with a `TickThrottler`
configured for a cost of 20 and a threshold of 1480. Each observation records
`[elapsed ticks, creative, slot, count, budget used, spawned]`. The test of the
Rust tick queue also covers an undelivered chunk, a full item list, the day-time
command and two independent players. Legacy creative still filters item types.

```sh
cargo test --release --locked -p bcore-protocol --lib --test block_actions -- creative drops::player:: player::chest::drops:: --test-threads=2
```

To reproduce the [client check](../../docs/metrics/java-client-26_3-player-drops.json),
throw one of 13 bread using Q, then restart on the saved fixture. Pick it up,
return to `6.5 65 4.5 0 21`, throw the whole stack with Ctrl+Q and collect it.
Give the player 7 eggs and 4 poplar logs. Teleport to `6.5 65 -5.5 0 24`,
run `kill <player>` and use Respawn. Collect the three stacks. Check `Thrower`
on both explicit throws and its absence on all three death drops. A movement
snapshot can be 200 active ticks old; check `OnGround` and `PickupDelay` before
using a saved position to guide pickup.

## Water and lava currents

`run_item_flow_reference.py` captures two runs per version with fixed fluid
levels in a synthetic Overworld. Compare `target/item_flow_26_3.json` with
`crates/bcore-protocol/data/item_flow_26_3.json`. Each vector contains native
state IDs for center, east, below east, above east, north, south and west,
followed by the flow at the center. The state digest uses one byte per ID:
bit 0 for blocking flow over a ledge, bit 1 for falling fluid and bits 2–5 for
sturdy non-ice faces in north, east, south, west order. The channel and wall
tests use real item entities with `ServerLevel.tickNonPassenger`. Each tick
records position XYZ, velocity XYZ, ground contact, fall distance and searches
for nearby items. The two NBT samples per release are from channel tick 5.

```sh
cargo test --release --locked -p bcore-protocol --lib --test block_actions -- blocks::contact::flow:: item_flow --test-threads=2
cargo run --release --locked -p bcore-protocol --example chest_fixture -- flow1 --item-flow
```

To repeat the [client check](../../docs/metrics/java-client-26_3-item-flow.json),
use the new fixture world and an empty inventory. In the console teleport to
`4.5 65 4.5 0 21`, give 3 bread and press Ctrl+Q in the client. Repeat at
`9.5 65 4.5 0 21` with 3 netherite ingots. Allow at least 200 active ticks
after each throw. Check X = 7.875 and 12.875 respectively in `bcore-items.dat`.
Restart with a copy of this world. Give the player fire resistance and pick up
both stacks. Check their UUIDs before pickup and all 25 columns after shutdown.
This fixture does not schedule changes to the fluid levels.

## Item catalogs and nested stacks

Compare `target/item_catalog_26_3.json` with the file of the same name under
`crates/bcore-worldgen/tests/data/`. Its `files_sha256` covers the four exports
in `target/item_catalog_26_3/`, mirrored in `crates/bcore-worldgen/data/loot_26_3/`.
The runner checks the historical 26.2 defaults and tags before writing anything.
Each nonempty item has six packet samples at its stack limit. The extra 777
click carries component hashes that the client predicts.

Compare `target/nested_item_26_3.json` with `crates/bcore-protocol/data/nested_item_26_3.json`.
The creative packet prefixes the length of each added component on the outer
stack. Cursor packets and nested templates encode components inline. Run
`cargo test --release --locked -p bcore-protocol --lib blocks::tests::catalog`
to check the fixtures. `run_creative_patch_reference.py` uses copies of actual
chest loot and checks their JSON against the seven persistent samples before
exporting creative packets. Compare the output with
`crates/bcore-protocol/data/creative_patch_26_3.json`. The TCP test
`creative_patches_require_creative_mode_and_survive_restart` checks refusals in
survival, native slot replies in creative and the saved inventory on reconnect.

## Damage to dropped items

`run_item_damage_reference.py` compares two fresh JVMs per release. Compare the
output with `crates/bcore-protocol/data/item_damage_26_3.json`. `defaults` lists
the exceptions to fire and explosion damage among nonempty stacks. `rules`
includes direct hits, pairs of contacts, fire timers, full paths, merges and
typed NBT. Each `paths[].ticks` row records `[state, sounds, searches, pose]`.
The state fields are health, remaining fire ticks, shared flags, alive, age,
pickup delay, count, velocity sync and frozen ticks. The pose contains XYZ,
velocity XYZ, ground contact and fall distance. The fixture uses still fluids
and keeps the powder snow in place. Each release has its own 14 packet bodies.

```sh
cargo test --release --locked -p bcore-protocol --lib -- blocks::drops:: blocks::life::environment:: blocks::profile::tests::recovery:: chunk_store::journal:: --test-threads=2
cargo test --release --locked -p bcore-protocol --test block_actions -- --test-threads=2
cargo run --release --locked -p bcore-protocol --example chest_fixture -- damage --item-damage
```

To reproduce the [26.3 client check](../../docs/metrics/java-client-26_3-item-damage.json),
start the server on the new `target/chest-fixture-damage` world with the
printed seed and view distance. Use an empty survival inventory. For each row
run `tp <player> <x> 65 4.5 0 <pitch>` and `give <player> <item> 3` from the
console, then press Ctrl+Q in the client. Leave the player at the launch point
until the stack clears the pickup radius.

| X | Pitch | Item | Expected result |
|---:|---:|---|---|
| 4.5 | 21 | bread | Fire destroys the stack. |
| 12.5 | 21 | nether_star | Soul fire destroys the stack. |
| 6.5 | 21 | bread | Lava destroys the stack. |
| 8.5 | 21 | netherite_ingot | Cactus destroys the stack. |
| 6.5 | 21 | netherite_ingot | The ingots cross lava with 5 health. |
| 10.5 | −15 | bread | Bread catches fire and water puts it out. |
| 4.5 | −15 | bread | The stack keeps burning beyond the fire block. |

Stop the server while the last stack is burning. On restart, compare the three
UUIDs in `bcore-items.dat`. The dry bread burns up as the column ticks. Give the
player `fire_resistance` and move to each surviving stack. Expect three ingots
and three bread in the inventory, no remaining entities and unchanged BCC files.

## Placing and breaking chests

`run_chest_edit_reference.py` captures `ChestEditReference` twice per release
and checks the block loot tables in both pinned JARs. Compare the result with
`crates/bcore-worldgen/tests/data/chest_edit_26_3.json`. The first five state
indices denote air, source water, flowing water at level 1, lava and stone.
The next 48 cover both kinds, all four facings, all three connection states
and both waterlogged flags. Each placement row holds the item, yaw, face,
secondary-use flag, replaced state, neighbors in N/E/S/W order and result.
`updates` is indexed by chest state, face and neighbor state. `update_order`
records the order used to notify adjacent blocks. The probe checks scheduled
water ticks at delay 5 without advancing the fluid simulation.

Removal rows carry the kind, seed, occupied flag, drops and next Java `long`.
The occupied layout uses 64 bread, 16 eggs, an iron pickaxe with damage 41 and
31 stone. An empty slot still consumes three position draws. The separately
sampled block reward checks position, vertical speed, delay and continuation;
the constructor draws its lateral speed from another source. The retained
histories read actual `ProtoChunk` and `LevelChunk` objects before and after
slot changes, removal and replacement. Level callbacks have controlled inputs.

```sh
cargo test --release --locked -p bcore-worldgen --lib generation::chest:: -- --test-threads=2
cargo test --release --locked -p bcore-protocol --lib --test block_actions -- --test-threads=2
```

For the [26.3 client scenario](../../docs/metrics/java-client-26_3-chest-edit.json),
use a fresh flat fixture, an empty survival inventory and the server console:

1. Run `give <player> chest 2`. Aim with `tp <player> 15.5 65 7.5 0 28`,
   place one chest, then use yaw/pitch `-18 27` and place the other.
2. Give the player 9 bread and 4 eggs. Aim at `0 24` and open the double chest.
   Press 1 over slot 27 and 2 over slot 0 (zero-based). Close the menu.
3. Mine the targeted half by hand. Walk forward to collect the bread and chest.
   Aim at `-18 24`, stop the server and restart with the same saved world.
4. Open the single chest and check the eggs. Close it, aim at `0 28`, place
   the collected chest, then use `0 24` and open the double chest. Take the
   eggs. Both halves should be empty, with 9 bread and 4 eggs in the hotbar.

## Chunk graphs

`run_chunk_graph_reference.py` runs `ChunkGraphReference` twice against each
verified release. Compare its output with `crates/bcore-worldgen/tests/data/chunk_graph_26_3.json`.
Each `tickets.ranges` row starts an inclusive interval: first level, highest
generation status, full status, loaded, block ticking, entity ticking. The last
interval ends at 255. The probe also reads the reverse maps for both status
types. The Rust tests expand the intervals, check both pyramids and reject
stages absent from the selected version.

```sh
cargo test --release --locked -p bcore-worldgen --lib generation::graph::
cargo test --release --locked -p bcore-worldgen --lib generation::request::
cargo test --release --locked -p bcore-protocol --test native_requests --test chunk_26_3_native -- --test-threads=2 --show-output
```

The final command replays `feature_sources_26_3.json` in its recorded order in
two fresh worlds. Expect `26.3 FULL state mismatches: 0/884736` once for
`worker=false` and once for `worker=true`. Both use the same nine columns,
seed `846692123413862008` and `generate-structures=false`.

## Build retention

`build_check.py` checks the current workspace and saves the server, benchmark,
test counts, source/private hashes and compressed sources without an expanded
copy. `compare_cache.py` builds the pinned baseline in the same Cargo target
directory, then alternates ten pairs of fresh processes. Its benchmark uses
ordered FEATURES requests and also hashes neighbours after subsequent writes.
This is an internal same-schema comparison, not native parity or TCP throughput.

After successful checks, `cleanup.py --candidate ... --comparison ... --output ...`
removes only `target/build` and the comparison's verified expanded baseline.
Server/benchmark executables, source archives, native artifacts, raw results,
commands and logs are retained. Failed gates block cleanup.
