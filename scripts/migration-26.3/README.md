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
python -B scripts/run_generation_check.py gameplay-26_3 -- python -B scripts/migration-26.3/run_gameplay_reference.py --preparation target/prepare-26_3/results.json --output target/gameplay-26_3
python -B scripts/run_generation_check.py survival-26_3 -- python -B scripts/migration-26.3/run_survival_reference.py --preparation target/prepare-26_3/results.json --output target/survival_26_3.json
python -B scripts/run_generation_check.py environment-26_3 -- python -B scripts/migration-26.3/run_environment_reference.py --preparation target/prepare-26_3/results.json --output target/environment_26_3.json
python -B -m unittest discover -s scripts/migration-26.3 -p 'test_*.py'
```

Reuse a successful preparation for subsequent captures. Libraries shared by both
releases are installed once, addressed by SHA-256. `prepare.py` verifies Mojang's
metadata and bundle SHA-1/size, inner bundle SHA-256 manifests, the pinned inner
server identity, and private-world membership/content before and after.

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
