# BCore

<p align="center">
  <a href="https://github.com/HVHBIGNAME/BCore/actions/workflows/ci.yml"><img src="https://github.com/HVHBIGNAME/BCore/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://HVHBIGNAME.github.io/BCore/"><img src="https://img.shields.io/badge/live-implementation_tracker-50e3c2?style=flat-square&amp;labelColor=111e31" alt="Live implementation tracker" /></a>
  <a href="docs/migration-26.3-2026-11-09.md"><img src="https://img.shields.io/badge/native_target-26.3_%2F_777-73aaff?style=flat-square&amp;labelColor=111e31" alt="Native target: Minecraft 26.3 / protocol 777" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-b89bff?style=flat-square&amp;labelColor=111e31" alt="MIT license" /></a>
</p>

A native [Minecraft: Java Edition](https://www.minecraft.net) server written in Rust, targeting **26.3 / protocol 777 / data version 5023** by default, with the legacy 26.2 / protocol 776 path available through `--protocol 26.2 --world world-26.2`. [SteelMC](https://github.com/Steel-Foundation/SteelMC) is the primary implementation reference.

BCore is an **independent implementation** (not a fork) aiming for vanilla parity while making better use of modern multi-core hardware — plus a native plugin system and a Bukkit/Spigot/Paper plugin bridge.

> **Status: alpha, vanilla parity incomplete.** Offline login, chunk streaming, chat, commands and persistence are implemented. Current work targets generation parity and responsive gameplay. See the [implementation tracker](https://HVHBIGNAME.github.io/BCore/) and [measured parity report](docs/parity-report.md).

[26.3 migration work](docs/migration-26.3-2026-11-09.md) has authenticated protocol
777 / data 5023 artifacts, native registries and native captures. The default
runtime now uses 26.3 worldgen (26.3 noise/density schema, material rules and
multi-noise biomes), 26.3 BCC admission and protocol 777 streaming; the legacy
26.2 path remains available with `--protocol 26.2`. 26.3 feature compatibility
and full vanilla parity are still in progress. The report also records the
pinned SteelMC, Horizon and Tuff implementation references.

**Текущий статус / Current status:** runtime по умолчанию — **26.3 / protocol 777 / data 5023**
(`--protocol 26.2 --world world-26.2` по-прежнему доступен как legacy-ветка).
[Граф генерации чанков](docs/feature-scheduling.md) учитывает 10 стадий 26.3
и 12 стадий 26.2. В 26.3 один запрос `TERRAIN` объединяет расчёт шума, построение
поверхности и вырезание пещер. При повторении записанного порядка 25 источников
FEATURES синхронная генерация и фоновый поток [воспроизвели все 884 736 состояний](docs/metrics/chunk-graph-26_3.json)
в одних и тех же девяти чанках без структур. Для перевода предметов и метаданных сущностей
проверены побайтно 38 и 7 образцов соответственно. Исправлено чтение первого
слота в `container_set_content`. В метаданных сущностей проверен перевод
125 общих типов частиц. Сервер обрабатывает действия с инвентарём, курсором
и второй рукой. Можно установить 253 вида полноразмерных блоков и два вида
сундуков. В выживании работают добыча рукой для 411 состояний, выпадение,
выбрасывание и подбор предметов.
Успешная установка расходует один блок. На [официальном клиенте 26.3](docs/migration-26.3-2026-11-09.md#java-client-263)
проверены вход, отображение мира, команды, инвентарь и цикл добычи и установки.
Тик сервера проверяет перемещение, опору и урон при падении. Работают голод,
насыщение, регенерация, 27 видов еды, опыт, эффекты, смерть и возрождение.
В [двух последующих сессиях клиента](docs/metrics/java-client-26_3-player.json)
проверены хлеб в основной руке, экран смерти, Respawn, движение и повторная добыча.
Сервер учитывает высоту воды и лавы, порядок контактов с огнём и рыхлым снегом,
удушье, урон от магмы, костров, кактуса и ягодных кустов. В [проверке окружения](docs/metrics/java-client-26_3-environment.json)
клиент показал горение, тушение, расход воздуха и его восстановление. Доступны 12 эффектов.
Обычные сундуки и сундуки-ловушки открываются на обоих протоколах. Два игрока
видят изменения одного сундука, предметы сохраняют компоненты при переносе,
а содержимое сохраняется в мире. Проверены 53 таблицы добычи и 166 вариантов заполнения.
В [проверке двойных сундуков](docs/metrics/java-client-26_3-double-chest.json)
обе пары пересекали границу чанков. После перезапуска меню Large Chest показало
все шесть рядов и обе чары на поножах. У ловушки доступна сила сигнала 0–15;
распространение сигнала по цепи редстоуна пока не реализовано.
В [проверке установки и разрушения](docs/metrics/java-client-26_3-chest-edit.json)
игрок поставил два сундука на границе чанков и сломал один из них. Из него
выпали 9 единиц хлеба и сам сундук. Во второй половине сохранились 4 яйца.
После перезапуска игрок вернул сундук на место и забрал яйца из общего меню.
При нехватке места для выпавших предметов сервер отменяет разрушение целиком.
В [клиенте 26.3](docs/metrics/java-client-26_3-chest.json) после повторного открытия
сундука в древнем городе сохранились обе чары на железных поножах.
Сервер сохраняет профили игроков в `players/data/<UUID>.dat` внутри мира.
После [перезапуска сервера и клиента](docs/metrics/java-client-26_3-profile.json)
игрок вернулся к сундуку под землёй с прежним опытом, огнестойкостью, предметами
и выбранным слотом. Поножи с курсора перешли в свободный слот инвентаря.
Выпавшие предметы хранятся в `bcore-items.dat` внутри мира. В [клиенте 26.3](docs/metrics/java-client-26_3-item-drops.json)
игрок выбросил одну единицу хлеба и ещё 12. Стеки объединились, пережили
перезапуск с тем же UUID и вернулись в инвентарь при подборе.
Огонь, огонь душ, лава и кактус могут уничтожить выпавшие предметы. Вода и
рыхлый снег их тушат. В [проверке после перезапуска](docs/metrics/java-client-26_3-item-damage.json)
один стек хлеба догорел, а второй, попавший в воду, игрок подобрал вместе
с тремя незеритовыми слитками, прошедшими через лаву.
Вода и лава переносят выпавшие предметы по уже загруженным блокам. В
[проверке двух каналов](docs/metrics/java-client-26_3-item-flow.json) течение
сместило оба стека на 3,375 блока вбок. Перезапуск сохранил оба UUID. Разлив
жидкостей и изменение их уровня по расписанию пока не реализованы.
Направление броска зависит от поворота и позы игрока. Сервер сохраняет UUID
бросившего и продолжает последовательность бросков после перезапуска. В
[клиенте 26.3](docs/metrics/java-client-26_3-player-drops.json) проверены Q,
Ctrl+Q, разброс трёх стеков при смерти и подбор всех 24 предметов после возрождения.
Предметы с наложенным проклятием утраты исчезают при смерти. Наблюдатели
сохраняют инвентарь. Броски из творческого меню ограничены по частоте.
В [каталоге 26.3](docs/migration-26.3-2026-11-09.md#item-catalog) появился
121 новый предмет. Команда `/give`, сундуки и профили учитывают лимиты
стеков этой версии. В creative доступны 118 новых типов без патчей компонентов.
В 26.3 можно ставить и добывать [пять блоков тополя](docs/migration-26.3-2026-11-09.md#poplar).
У бревна и древесины ось зависит от выбранной грани. Освещение учитывает
все 35 723 состояния блоков, включая новые породы деревьев.
Сервер сохраняет изменения чанков, предметов и профилей одного снимка вместе. После прерывания
процесса сервер [восстанавливает запись при открытии мира](docs/migration-26.3-2026-11-09.md#save-recovery).
Для резервной копии остановите сервер и сохраните весь каталог мира, включая
скрытые файлы и подкаталоги. Старые сборки могут отклонить мир с сохранёнными
повреждёнными, горящими или замёрзшими предметами, а также новые поля
`Thrower` и `bcore.drop_random` в файлах предметов и профилей.

[BCore Status для Android](android/README.md) собирается для `arm64-v8a` и
`x86_64`. Все 13 методов JNI проверены на JVM. На эмуляторе Android 13 x86_64
проверены запуск и обновление экрана. Приложение показывает локальное состояние
в памяти через `bcore-ffi`. Запуск игрового сервера на телефоне, проверка на
ARM64, релизная подпись, полные игровые механики
и логотип остаются открытыми.

### Панель сервера / Read-only dashboard

После запуска BCore откройте **http://127.0.0.1:25575/** на том же компьютере.
По адресу из строки `read-only dashboard` доступны график TPS за минуту или
пять минут, среднее и максимальное время игровой логики, время мира, сложность,
пакеты чанков в кеше и список игроков. Панель встроена в исполняемый файл.
Состояние обновляется каждые пять секунд. При потере связи остаются последние
показания с предупреждением. [Снимки панели](https://hvhbigname.github.io/BCore/admin.html) ·
[Результаты проверки на обоих протоколах](docs/metrics/dashboard-26_3.json).

The dashboard and [JSON API](docs/control-api.md) share the same listener.
`GET /runtime` adds a live snapshot. `GET /health`, `/metrics` and `/players`
retain their existing formats. The listener is read-only and has no authentication
or TLS. Keep the default loopback bind or use `--control-host` and `--control-port`
on a trusted network only.

The [26.2 migration checkpoint](docs/migration-26.2.md) includes **886 passing
workspace release tests**, native decoding of **1,179 BCore frames / 127 terrain
packets**, reconnect/process-session checks and a saved-block edit observed after
restart. Shared registries and BCC v6 bind numeric IDs to the authenticated target.

<img src="site/assets/migration-26_2.svg" alt="Historical 26.2 migration: 886 passing release tests, 1179 native-decoded frames, 127 terrain packets and a persisted edit after restart." width="100%" />

[Authoritative creative block gameplay](docs/creative-block-gameplay-2026-10-25.md)
adds tick-owned full-cube break/place, hotbar selection, viewer updates and dirty
save/restart checks: **921 passing workspace tests**, **6 actual TCP scenarios**,
**25 native codec cases**. Full physics, menus and survival remain in development.

[Axis-only creative gameplay](docs/creative-pillar-gameplay-2026-10-26.md) extends
that slice with **56 pillar items / 168 states**, selected X/Y/Z placement and
instant creative break. **336 repeat-matching native placement/codec cases** and
**43 focused tests**, including three new TCP scenarios, verify current viewers,
negative/chunk-border coordinates, canonical reads, dirty saving and restart.
That workspace checkpoint is **927 passed / 0 failed / 4 ignored**, 72 suites.

[Runtime responsiveness](docs/runtime-latency-2026-10-27.md) adds nonblocking action
ingestion, revisioned asynchronous saving, partial-frame recovery and client-paced
chunk delivery. That checkpoint is **939 passed / 0 failed / 4 ignored**.
The 32-break TCP regression improves from **1881 to 244 ms median**; repeated
production probes report **20 TPS** during generation, including **488 actual
place/break actions** with saved readback. The report retains latency tails,
delivery-rate tradeoffs and the exact before/after BCore workload.

[Creative-flight chunk delivery](docs/creative-flight-2026-10-27.md) adds refreshable
view demand and movement-ahead admission. That flight checkpoint is **945 passed /
0 failed / 4 ignored**. Across eight frozen TCP trajectories, **2522 samples** have
the current and nearest 3×3 chunks loaded. Fresh-flight median forward margin is
**88 blocks**, versus **16/24/24** before; the 60-second check stays at least **80
blocks ahead**. All new session windows report 20 TPS, and 490 actual block edits
retain ordered updates and saved readback. Full-view GUI and Java comparisons
remain separate checks.

[Development status, cleanup and open requirements — updated 2026-10-27](docs/development-status-2026-10-24.md).

<p align="center">
  <a href="#generation-accuracy">Accuracy</a> ·
  <a href="#performance-comparison">Performance</a> ·
  <a href="#current-work">Progress</a> ·
  <a href="#building">Run BCore</a> ·
  <a href="docs/metrics/README.md">Measurement data</a>
</p>

## Generation accuracy

<img src="site/assets/generation-accuracy.svg" alt="Historical broader-corpus checks: zero state or biome differences in 91 requests; 40 scored light snapshots match. The older three-region snapshot has 96.99% exact-state matches. The latest four-history checkpoint is reported separately below." width="100%" />

**Historical 26.1 retained implementation:** [791 passing workspace release tests](docs/metrics/noise-final-validation-2026-10-21.json),
zero failures, and four fresh schema-3 histories with **27/27 requested** and
**52/54 watch** scored matches. The four known LIGHT/SPAWN status fields remain
different; implementation coverage stays Partial.

**Earlier broader corpus:** 91 requests across 15 matching native execution histories,
with **0 block-state, biome, source-order or scored-light differences**. That is
8,945,664 block-state observations, including air and repeated snapshots.
The [2026-10-10 evidence](docs/metrics/checkpoint-2026-10-10.json) adds the
three-request desert-well witness on the same published executable. It retains
the October 8 **665 passing workspace tests** on unchanged Rust sources; this is
an expanded replay checkpoint, not a newly run full test suite.

The older three-region comparison remains **286,047 / 294,912 states (96.99%)**,
768/768 terrain heights and 4,608/4,608 biome cells. It uses an older executable
and a different capture history. **Neither result means 100% worldgen completion.**
The remaining **36 NBT field differences** and **70 WG-heightmap presence differences**
are tracked with FULL conversion and other omissions in the
[detailed report](docs/parity-report.md).

### Concrete fixes

<img src="site/assets/regression-fixes.svg" alt="Before/after on identical native histories: fossil state differences 269 to zero across eight requests and 103 to zero across three FULL requests; desert-pyramid differences 7627 to zero across eight requests. Counts include repeated snapshots." width="100%" />

- **Trial chambers:** native decorated-pot NBT handoff now lets the neighbouring
  andesite stream finish. All nine before/after dependency chunks and RNG
  continuation witnesses match the native capture.
- **Jungle adjacency:** 10,212 native stair updates and 9,360 bamboo updates verify
  live neighbour reads, shape changes and scheduled-tick order.
- **Fossils and desert pyramids:** three parallel repair tracks reproduced missing
  terrain and deferred-NBT behavior. Fossils remove **269 + 103** differing block
  observations; desert pyramids remove **7,627**. The integrated histories match
  their native templates, shared RNG, geometry, chest flags and archaeology.
  [Implementation and native evidence](docs/generation-milestone-2026-10-07.md).
- **Desert wells:** the published main executable also matches the three-request
  seed-42 witness, including the adjacent chunk, repeated request and archaeology
  block-entity data.

## Performance comparison

The [creative-flight report](docs/creative-flight-2026-10-27.md) measures delivered
terrain ahead of a 21.78-block/s trajectory: fresh-run minimum margins rise from
**0/8/8 to 72/72/80 blocks**, including alternating frozen confirmations. It retains
all run distributions, the movement-priority tradeoff and the separate CPU profile.

The [runtime before/after report](docs/runtime-latency-2026-10-27.md) measures
generation-time correction p95 **1718/1781 → 141/187 ms** against the previous BCore
build. Median correction latency rose **93 → 125 ms**, and client-paced delivery
sent fewer chunks. These runtime results are separate from the Java kernel
comparison below; whole-server Java superiority remains an open goal.

<img src="site/assets/performance-26_2.svg" alt="Measured BCore versus Vanilla 26.2 NOISE throughput at one, two and four workers: BCore 47.79, 83.98 and 156.81 chunks/s; Vanilla 49.77, 74.03 and 215.35. All block, ordered mark and WG-heightmap fingerprints match. This is a bounded kernel workload." width="100%" />

This chart compares the **terrain material-fill kernel** in BCore and the authenticated
Vanilla 26.2 JAR on the same machine, seed, eight chunks and worker budgets.
It includes aquifers, noise ore veins, fluid postprocessing requests and both
worldgen heightmaps; it excludes server startup, later generation stages,
storage, packets and gameplay. It is **not a full-server TPS ranking**.
Bars show medians; whiskers show variation between fresh processes.

The 26.2 baseline measures **47.79 / 83.98 / 156.81 chunks/s for BCore** and
**49.77 / 74.03 / 215.35 for Vanilla** at 1/2/4 workers. BCore is faster at two
workers in this run; Java is faster at one and four. All **18 process records**
match blocks, ordered marks and both WG maps, with **180 warmup and 180 measured
batches** retained. The host is unisolated; this is a baseline, not a cross-version
optimization gain.

[26.2 timings and frozen-input provenance](docs/metrics/noise-fill-wg-v2-baseline-26_2-2026-10-24.json) ·
[Hardware, controls and reproduction commands](docs/performance.md)

The [fresh CPU profile](docs/performance-profile-26.2-2026-10-24.md) collected
**4,002 leaf samples** with matching kernel outputs. It identifies interpolation
and noise/density evaluation as current optimization targets; sampled diagnostic
timings are excluded from these throughput numbers.

The [October 26 cache experiments](docs/performance-experiments-26.2-2026-10-26.md)
retain **126 matching process records** and two alternating frozen confirmations
per candidate. Both lookup/storage variants were rejected after mixed or
regressing results; production source bytes were restored. The Java performance
goal remains open.

### Historical 26.1 optimization series

The separate [October 21 run](docs/metrics/noise-fill-wg-v2-final-2026-10-21.json)
measures **39.60 / 71.13 / 140.00 chunks/s for BCore** and **44.16 / 88.43 / 198.41
for Vanilla 26.1**. These historical measurements retain their original target.

Selective density outlining, chunk-owned indexed interpolation and borrowed-point
evaluation produced a directly measured **2.02–2.45× gain** against the October 18
checkpoint in two alternating frozen comparisons. All 18 individual pairs
improved, with matching block/effect/WG-map fingerprints. The
[complete series](docs/metrics/noise-fill-wg-v2-series-2026-10-21.json) preserves
every process's warmup and measured durations, including rejected experiments.
Historical gains from different sessions are not multiplied into this result.

[Exact timings, optimization series, hardware and reproduction commands](docs/performance.md) ·
[Final measurements and hashes](docs/metrics/noise-fill-wg-v2-final-2026-10-21.json)

The later cell-miss, constant-operand and Perlin-rounding prototypes were
**rejected and restored** after mixed or regressing comparisons. Their
[experiment report](docs/performance-experiments-2026-10-21.md) records the checks
and timings; they contribute no production speedup.

## Current work

<img src="site/assets/generation-pipeline.svg" alt="Runtime pipeline through SPAWN with explicit inputs, world-local clocks and partial coverage. FULL conversion and remaining terrain families are incomplete." width="100%" />

| Delivered | Current focus | Following work |
|---|---|---|
| Shared cross-chunk generation; native light storage and updates | Ticket-driven FULL conversion, remaining terrain families and broader seed samples | Worldgen-heightmap retirement, saved-holder hydration, Nether/End |
| Fossils; villages, ancient cities, trail/trial jigsaws; treasure, huts, jungle, desert pyramids and **desert wells** | Preserve real native behavior across combined request histories | Remaining structure families, persistent generation graph |
| Shared 26.2 registries; BCC v6 admission; world-local clocks; native-decoded reconnect/restart; matched 26.2 NOISE baseline and fresh CPU profile | FULL boundaries and source-owned runtime effects | Isolated interpolation/noise optimization with exact-output and paired-run gates |
| Creative full cubes, survival mining, persistent item drops, merging, pickup, player menu, single and double chest windows, environmental damage, food, effects, XP, respawn and offline player saves | Dynamic collisions, chest placement and other containers | Neighbour callbacks, redstone propagation, combat and mob AI |

Project updates and evidence are published together in the
[tracker](https://HVHBIGNAME.github.io/BCore/), [parity report](docs/parity-report.md)
and [roadmap](docs/roadmap.md).

## Highlights

- Native Rust, multi-crate workspace (bounded contexts).
- Protocols 777 and 776: strict handshake admission, status, offline login, configuration and play.
- Native plugin system: trait-based `Plugin`, thread-safe `PluginManager`, events, dynamic `.dll`/`.so` loading.
- Data-driven seed-based Overworld generation with bundled assets and offline vanilla-reference tests. Trees, caves, ores and structures are not yet block-for-block compatible.
- Shared, status-aware generation across chunk requests, with explicit source coverage and persisted generated block-entity data, ticks and postprocessing marks.
- JVM virtualization bridge for Bukkit/Spigot/Paper plugins (ADR-0001) — loads an original `.jar` and invokes `onEnable`.

## Crates

| Crate | Purpose |
|---|---|
| `bcore` | Server binary |
| `bcore-core` | Shared types, version constants, protocol primitives |
| `bcore-protocol` | Protocols 777 and 776: login/play, commands, streaming and versioned persistence |
| `bcore-ffi`, `bcore-jni` | C and Android bindings for local server status |
| `bcore-plugin` | Native plugin API and manager |
| `bcore-plugin-java` | JVM bridge for legacy Java plugins |
| `bcore-worldgen` | Deterministic seed-based generation |
| `bcore-registry` | Authenticated shared block/state/item/entity/attribute identities |

## Building

```bash
cargo build --workspace --release --locked -j 1
cargo test --workspace --release --locked --no-fail-fast -j 1 -- --test-threads=2
```

Run the server:

```bash
cargo run -p bcore --release --locked -- --seed 846692123413862008 --host 127.0.0.1 --port 25565
```

Use a **Java 26.3** client and connect to **127.0.0.1:25565**. The server uses offline
login. The default fresh world is `world-26.3`; `--world` and `--seed` select an
explicit world identity. Legacy 26.2 requires `--protocol 26.2 --world world-26.2`
with a Java 26.2 client. Operators and bans are stored inside that world root.
`--view-distance` sets the radius in chunks (1–32, default 32). The GUI smoke
test uses `--view-distance 2` and an isolated world on loopback.

Operators and the console can use `/ban <name> [reason]`, `/banlist [page]`
and `/pardon <name>` (alias `/unban`). A name ban disconnects active sessions
and blocks logins regardless of ASCII case. The world stores the names and
reasons in `banned-players.json`. Offline players can choose another name,
so keep the server on a trusted network. `/msg`, `/tell` and `/w` deliver
plain system messages to one online player and echo them to the sender.

Operators can query `/gamerule keep_inventory` or set `/gamerule keep_inventory true`.
Both versions accept all 58 built-in rule names, with or without `minecraft:`.
`/gamerule advance_time false` freezes both day clocks; `/time set midnight`
still changes the Overworld clock. Use `/weather rain 30s`, `/weather thunder 1d`
or `/weather clear`. `/gamerule advance_weather false` pauses weather timers
while rain and thunder still fade in or out. See the [gameplay tracker](https://hvhbigname.github.io/BCore/#branch-gameplay)
for current limits. Rules, difficulty, weather and time persist in
`bcore-game-rules.dat` under the world root. Only [the listed mechanics](docs/migration-26.3-2026-11-09.md#game-rules)
currently use the stored values.

Player saves use case-sensitive offline names and gzip-compressed NBT. Use a
trusted network: anyone who connects with the same name can use that offline
profile once its owner disconnects. Stop the server before backing up the world,
including `players/data/` and `chunks/`. A damaged or incompatible profile
prevents that player from joining. Importing arbitrary vanilla `.dat` files is
unsupported. See [player save details](docs/migration-26.3-2026-11-09.md#player-data).

BCC v6 checks the seed, data/protocol version and registry fingerprint before
loading. Older or foreign saves require a separate compatible build; this migration
does not convert them. The worldgen data ships inside the executable.
`BCORE_DATAPACK` optionally selects an external extracted datapack for development.
See [26.3 migration notes](docs/migration-26.3-2026-11-09.md) and
[legacy 26.2 validation scope](docs/migration-26.2.md).

### Generate with explicit coverage

The worldgen API retains neighbouring work across requests and reports missing
stages alongside the generated chunk:

```rust
use bcore_core::ChunkPos;
use bcore_worldgen::{generation::ChunkStatus, GenerationWorld};

let world = GenerationWorld::new(846692123413862008);
let result = world.generate_to_status(ChunkPos::new(14, 8), ChunkStatus::Light)?;

println!("Block states: {}", result.chunk.states().len());
println!("Complete native coverage: {}", result.coverage.is_complete());
for missing in &result.coverage.missing_stages {
    println!("{}: {}", missing.status, missing.reason);
}
```

Charts are committed SVGs generated from versioned evidence. To check them:

```bash
python scripts/render_readme.py --check
```

## Documentation

- [Implementation tracker](https://HVHBIGNAME.github.io/BCore/)
- [26.3 migration and gameplay verification](docs/migration-26.3-2026-11-09.md)
- [Open requirements and roadmap](docs/roadmap.md)
- [Measured parity report](docs/parity-report.md)
- [26.2 migration, protocol validation and fresh-world instructions](docs/migration-26.2.md)
- [Performance comparison and methodology](docs/performance.md)
- [Published measurement data](docs/metrics/README.md)
- [Worldgen parity plan](docs/worldgen-parity-plan.md)
- [Native feature scheduling](docs/feature-scheduling.md)
- [Generated tree effects, persistence and tick preparation](docs/tree-effects.md)
- [Architecture](docs/architecture.md)
- [Reference projects](docs/references.md)
- [Paper/Purpur patch strategy](docs/paper-purpur-patches.md)
- [ADR-0001: plugin translation strategy](docs/adr/0001-plugin-translation-strategy.md)

## License

MIT — see [LICENSE](LICENSE).
