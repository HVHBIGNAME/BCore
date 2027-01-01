# 0.7.0-alpha.1 — bounded runtime and honest parity

Default runtime is now Minecraft **26.3 / protocol 777 / data 5023**; legacy
26.2 / protocol 776 remains available through `--protocol 26.2`. This is an
**alpha**, not a complete vanilla-compatible server.

## Changes
- The [read-only dashboard](control-api.md) runs at `http://127.0.0.1:25575/`.
  It shows tick history, gameplay timings, chunk payloads and online players.
  The new `GET /runtime` endpoint does not change the three FFI/JNI responses.
  The panel has no authentication or TLS. Keep the HTTP port on a trusted network.
- Water and lava currents now move dropped items in loaded Overworld terrain.
  The server checks depth, waterlogged blocks, ledges and vertical flow along
  walls. [Client observations](metrics/java-client-26_3-item-flow.json) cover
  two channels, a restart and pickup. Scheduled spreading remains open.
- Q, Ctrl+Q and menu throws now use the player's look direction and eye height.
  Items scatter on death, applied Curse of Vanishing removes affected gear,
  and spectators keep their inventory. The [Java 26.3 client check](metrics/java-client-26_3-player-drops.json)
  follows 24 items through death, respawn and pickup. Back up the entire world
  before upgrading. Older builds can reject the new `Thrower` and player
  `bcore.drop_random` fields.
- A negative creative slot now throws a validated stack without taking anything
  from the hotbar. Each connection has a separate rate limit. The server saves
  the item's creation and the player's random state together.
- `/ban`, `/banlist`, `/pardon` and `/unban` now use the world's name bans on
  both protocols. A failed save leaves the previous list in effect. Offline
  names provide no account authentication.
- `/msg`, `/tell` and `/w` now reach the named player. The command log records
  the command name and omits the arguments.
- Java 26.3 players can place and mine poplar planks, logs, wood and both
  stripped variants. The clicked face sets the axis. Lighting now covers
  all 35,723 block states and uses climate data for all 67 biomes.
- Creative slots accept the seven persistent component formats used by chest
  loot, including damage, enchantments and base potions. BCore rejects unknown
  components, removals and duplicate keys. The legacy item filter still applies.
- The 26.3 inventory now uses native stack limits, defaults and tags for all
  121 new items. `/give`, chest transfers, drops and player saves use the
  world's [item catalog](migration-26.3-2026-11-09.md#item-catalog).
  Creative accepts 118 new types without component patches. Older builds may
  reject saves containing new items. Back up the entire world before upgrading.
- Fire, soul fire, lava and cactus can destroy dropped items. Water and powder
  snow put them out. The server saves health, burning and freezing with each
  stack. A lethal hit prevents pickup on the same tick. The [26.3 client check](metrics/java-client-26_3-item-damage.json)
  follows burning bread, extinguished bread and fire-resistant netherite through
  a restart. Back up the whole world before upgrading: earlier builds can reject
  item files that contain damaged, burning or frozen stacks.
- Chunk requests now follow the [10-stage 26.3 graph](feature-scheduling.md).
  TERRAIN runs noise, surface construction and carving in one stage. The 26.2
  graph retains 12 stages. Both releases reject unsupported stages and mixed
  BCC batches before admission. The [comparison](metrics/chunk-graph-26_3.json)
  covers generation and loading dependencies, all 256 ticket levels per release
  and the same nine captured 26.3 chunks through direct and worker requests.
- Place normal and trapped chests with either hand, including across chunk
  boundaries. Sneak against a compatible single chest's side to join it.
  Breaking one half closes affected windows and releases only that half's
  contents. Survival also drops the block. If the drops would exceed the
  1,024-entity limit the chest stays intact. The [26.3 client check](metrics/java-client-26_3-chest-edit.json)
  covers placement, transfer, mining, pickup and rebuilding after restart.
- Dropped items retain their UUID, stack components, position, velocity, age and
  pickup delay across restarts. Compatible stacks merge when the combined count
  fits. The [Java 26.3 client check](metrics/java-client-26_3-item-drops.json)
  follows 13 bread through two throws, a merge, a restart and a pickup. The
  world-wide limit is 1,024 item entities.
- A gameplay save commits dirty columns, `bcore-items.dat` and offline player files together.
  On restart, the server [finishes interrupted saves](metrics/gameplay-save-recovery-26_3.json)
  before accepting players. Conflicting files block recovery. Stop the server
  before copying a world and include the hidden journal directories.
- Double and trapped chest windows share changes across both halves, even
  when the blocks belong to different columns. Each half keeps its own loot
  key and saved items. The [Java client restart check](metrics/java-client-26_3-double-chest.json)
  covers both 54-slot containers. Trapped chest signal strength is available
  on `ServerState`. Redstone propagation and scheduled fluid simulation remain open.
- Offline players return at the saved position with their inventory, selected
  slot, offhand, game mode, health, food, XP, exposure timers and active effects.
  The [Java 26.3 restart check](metrics/java-client-26_3-profile.json) covers a
  shutdown with an enchanted item on the cursor. Profiles use case-sensitive
  offline UUIDs under `players/data`. A duplicate login or incompatible profile
  is rejected before login success. Only BCore's versioned profile format is
  supported. Keep offline servers on trusted networks.
- Single chests now share slot changes between viewers and save the result in
  the owning BCC chunk. Both releases match 166 seeded fills across 53 tables.
  The [Java client check](metrics/java-client-26_3-chest.json) covers enchanted
  leggings, soul torches and reopening an ancient city chest. Spectators can
  inspect filled chests. Map and camp loot, locks and custom names remain open.
- `/give` uses the shared item catalog and respects stack limits. `/data get entity`
  includes supported item components. `/tp` accepts optional absolute yaw and pitch.
- Player breathing, fire and freezing now follow the delivered terrain and the
  order of accepted movement. Server-side damage includes drowning, lava, fire,
  campfires, magma, cactus, suffocation, freezing and moving through berry bushes.
  `fire_resistance`, `water_breathing` and `breath_of_the_nautilus` raise the
  supported effect count to 12. Operators can inspect `Air`, `Fire` and
  `TicksFrozen` with `/data get entity`. [Java client observations](metrics/java-client-26_3-environment.json).
- The gameplay tick validates movement, teleport replies, ground contact and falls.
  Player state includes hunger, regeneration, 27 plain foods, effects, XP, death,
  inventory drops and respawn. Protocol 777 now distinguishes a change of mining
  face, release of the active hand and an offhand swap. The [client checks](metrics/java-client-26_3-player.json)
  include a death-screen click, subsequent movement and saved-block readback.
- The CLI accepts `--view-distance 1` through `--view-distance 32`. `/version`
  and `/about` report the admitted world's Minecraft and protocol versions.
- The server tracks mining, cracks, item drops, delayed pickup and block placement
  on the game tick. Both wire versions have TCP tests for mining and restart.
  The [Java 26.3 client check](migration-26.3-2026-11-09.md#java-client-263)
  verifies a grass block, air and placed dirt at the same saved coordinates.
- Embedded worldgen data: standalone binaries and tests use the same generator.
- Structural climate parsing, quantized distance and complete 3D biome palettes.
- Leaf-litter placement, corrected selector defaults and chunk-edge wrapping fix.
- NormalNoise sampling without per-sample permutation-array cloning; bounded
  worker density caches.
- Bounded chunk-generation lookahead and less competition between whole-chunk
  jobs. Spawn height uses generated/saved terrain instead of prototype noise.
- Client permission events on join, `/op` and `/deop`; operator authorization for
  the F3+F4 switch packet.
- Coordinate-addressed parity captures, offline vanilla references and refreshed
  GitHub Pages statistics. The old tracker produced NaN for `in progress` entries.
- Plugin callbacks now run without holding the plugin-manager or handler lock;
  reentrant subscription is covered by tests.
- Per-player outbound queues reject payloads beyond 8 MiB and disconnect slow
  clients deterministically; the TCP accept loop caps live workers at 64.

## Measured scope
One seed, three 16×16 regions: **768/768 terrain heights**, **4608/4608 biome
cells**, **95.85% exact block states including air**. The old low terrain figures
were a transposed-grid measurement bug. Trees, ores, aquifers, structures and
cross-chunk decoration remain incomplete; one sampled region regressed in block
match while the other two improved. See `docs/parity-report.md` for raw counts.

Existing saved chunks keep their previous generator output. For visual comparison,
run the binary in a separate empty working directory instead of deleting an
existing world. The executable contains its worldgen data; no JAR is needed to run.

## 26.3 status

The 26.3 default path now has authenticated protocol 777 join/config/play,
chunk streaming, BCC persistence, 26.3 noise/density schema and router parity,
42 parsed material-rule assets, 26.3 biome parameters and a 26.3 worldgen graph.
Native biome references (20 quart samples and all 13,824 quart
cells in the 9 captured chunks) match the Rust generator exactly, and the
9 captured 26.3 chunks reach 0/884,736 full block-state mismatches when the
captured native FEATURES source order is replayed. Item-stack component patch
translation and entity metadata remapping are now validated against fresh
native 26.2/26.3 captures (38 component samples + 7 metadata samples). The
container content translator preserves the first slot and the cursor. The 125
shared particle types now translate in metadata; version-exclusive components
remain unsupported. Live light updates use 777 BitSets. Configuration accepts
client settings and brand, followed by an explicit load-start event and inventory
before terrain. The Android debug APK includes arm64-v8a and x86_64. The host JVM
exercised all 13 JNI methods, and Android 13 x86_64 displayed the local status
snapshot at startup and after Refresh.
Remaining open items include complete 26.3 configured-feature parity beyond the
captured history, wider client coverage, Android release signing/ARM64
validation and full survival/entities/physics/containers. Do not use a 26.2
world as a 26.3 world.

Workspace release verification through dropped item damage: **1,186 passed / 0 failed / 4 ignored**
across 79 suites (InstaBox `bcore-tests`, 1 January 2027).
