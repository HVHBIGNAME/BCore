# BCore — дорожная карта переноса ванильных механик на натив

> **31 декабря 2026: Minecraft Java 26.3 / протокол 777 / data version 5023.**
> Сервер по умолчанию открывает отдельный `world-26.3`. Для 26.2 нужен флаг
> `--protocol 26.2`. [Отчёт](migration-26.3-2026-11-09.md#java-client-263):
> 1076 тестов прошли, 4 пропущены. В Java-клиенте проверены падение, еда,
> смерть, возрождение, движение, добыча, подбор, установка, горение, тушение,
> дыхание под водой и [урон при утоплении](metrics/java-client-26_3-environment.json).
> Совпадение 884 736 состояний получено при повторении одной истории FEATURES.
> Остаются другие истории, полноценный FULL, сравнение 7500 чанков, игровые
> механики и сравнительные замеры производительности.

> Историческая проверка 2026-10-27: **26.2 / протокол 776 / data version 4903**.
> Закреплены общие registry IDs и BCC v6 с проверкой версии, сида и fingerprint.
> Workspace checkpoint: **945 passed / 0 failed / 4 ignored**, 72 suites.
> Creative flight: refreshable demand и приоритет движения; **2522 samples** без
> пропусков current/nearby 3×3, fresh minimum **0/8/8 → 72/72/80 блоков впереди**.
> Минутный полёт держит минимум 80 блоков; 490 actual edits и durability проверены.
> Runtime: bounded nonblocking actions, generation handoff, partial-frame recovery,
> client-paced chunks и async dirty saves с revision-aware durability ack.
> 32-break median **1881 → 244 ms**; 488 actual edits и 20 TPS при generation проверены.
> Creative stateless + axis-only full-cube gameplay: **253 items / 365 states**,
> tick-owner edits, current viewers, dirty save/restart. Новый pillar oracle:
> **336 cases / 56 items / 168 states**; **43 focused tests / 3 новых TCP scenarios**.
> Native migration codecs ранее декодировали **1179 пакетов / 127 terrain packets**;
> historical checkpoints 886/903/921/927/939 сохраняют свои identities.
> FULL, физика, menus/playerdata, survival и online auth остаются неполными.
> NOISE baseline — **47,79 / 83,98 / 156,81 BCore** против **49,77 / 74,03 / 215,35 Java**
> при 1/2/4 workers; profile — **4002 leaf samples**. Два seeded-cache experiments
> отклонены после **126 matching processes** и повторных frozen confirmations;
> production inputs восстановлены, общего Java superiority не установлено.
> [Последний статус](development-status-2026-10-24.md) · [Gameplay](creative-pillar-gameplay-2026-10-26.md)
> · [Flight](creative-flight-2026-10-27.md) · [Runtime](runtime-latency-2026-10-27.md)
> · [Performance](performance-experiments-26.2-2026-10-26.md) · [Запуск](migration-26.2.md).

> Обновление 2026-10-10: разработка и эталоны остаются на **26.1 / протоколе 775**.
> Три параллельных направления исправили фоссилии, пустынные пирамиды и ленивую
> материализацию block entities. Полный прогон 8 октября: **665 passed / 0 failed / 4 ignored**;
> Rust-код после отклонения двух экспериментов не изменён. На одном frozen executable:
> **91 запрос / 15 историй**, 0 расхождений блоков/биомов, включая новый main replay desert_well;
> **40 совпавших снимков света**. Остались 36 NBT-полей и 70 WG-presence различий.
> Приоритет — точность мира: недостающие features/структуры, расширенная выборка
> сидов и реальный ticket-driven FULL. `.bcc` v5 сохраняет pending NBT отдельно.
> Параллельный приоритет — профилирование и оптимизация NOISE: опубликованный замер
> принятой реализации — **44,14 против 202,77 чанка/с Java** при четырёх workers.
> Два эксперимента 9 октября отклонены после парных замеров; дополнительного ускорения
> не заявляем. Следующий шаг — свежий профиль текущей реализации, а не перенос старых
> процентов затрат на уже изменённый алгоритм.
> SPAWN подключён к retained world, сохранению и начальным пакетам; живые обновления
> часов/настроек ещё требуют подключения. Полного паритета мира пока нет.
> [Новые исправления и доказательства](generation-milestone-2026-10-07.md).
> Графики и проверяемые данные — в [README](../README.md),
> [parity-report.md](parity-report.md) и [performance.md](performance.md).

> Цель: независимый нативный сервер для Minecraft Java 26.3 с проверками
> поведения против официального сервера и воспроизводимыми измерениями скорости.

## Эталоны (ground truth)

| Источник | Роль | Лицензия | Как использовать |
|---|---|---|---|
| `target/native/26.3/server.jar` | текущий эталон | проприетарная Mojang | генерация, протокол 777, таблицы состояний и игровые пробы |
| `target/vanilla-776/versions/26.2/server-26.2.jar` | legacy-эталон | проприетарная Mojang | нативные захваты 26.2, внутренние registry IDs и сравнения версий |
| `target/vanilla-775/versions/26.1/server-26.1.jar` | исторический эталон | проприетарная Mojang | сохранённые parity fixtures и измерения с явным историческим контекстом |
| [PaperMC/mache](https://github.com/PaperMC/mache) | декомпилированный сервер (Mojang mappings + Parchment) | LGPL-3.0 + Mojang proprietary | **читать** ванильную логику, портировать *поведение*, не копировать код |
| [SteelMC](https://github.com/Steel-Foundation/SteelMC) | референс архитектуры (worldgen pyramid, parallel lighting, native plugins) | AGPL-3.0 | смотреть подход (не копировать, у нас MIT) |
| Paper/Spigot patches | оптимизации (Moonrise, Alternate Current, hoppers) | GPL/MIT (патчи) | переносить *идеи* оптимизаций в натив |
| [anvil-nbt](https://github.com/driedpampas/anvil-nbt) | NBT/Anvil библиотека | **GPL-3.0** | ⚠️ НЕ использовать — GPL несовместим с MIT |

### Лицензионное решение (важно)
- **anvil-nbt — GPL-3.0.** Включение в MIT-проект делает весь проект GPL. У нас уже есть
  собственный `nbt.rs` (bcore-protocol) — развиваем его, а не тянем GPL-зависимость.
  (Альтернатива: перейти на AGPL как SteelMC — решить позже, сейчас MIT.)
- **mache — LGPL + Mojang proprietary.** Декомпиляция неточна. Используем строго как
  *справочник* для понимания семантики (порядок операций, формулы), реализуем своё.

## Текущее состояние BCore (v0.7.0-alpha.1)

Реализованы вход в офлайн-режиме, чат и часть команд,
общий стадийный worldgen до SPAWN с явным неполным покрытием, сохранение чанков и
генерируемых эффектов, установка полных блоков, ограниченная добыча рукой,
инвентарь игрока, выбрасывание и подбор предметов, статические формы столкновений,
проверка движения, падение, дыхание, горение, замерзание и контактный урон,
голод, 27 видов еды, 12 эффектов, опыт, смерть и возрождение,
view distance 1–32, client-paced streaming с обновляемым спросом и приоритетом движения,
revisioned async chunk saving,
20 TPS в проверенных runtime-нагрузках, stdin-консоль, спектатор, F3+F4,
стриминг вагонеток, native plugin API + JVM-мост (M1).

Не готово (по приоритету): полный мир 1в1, FULL/ticket lifecycle, полный набор настроек SPAWN и сохранение графа,
физика/коллизии/poses, прочие stateful blocks/neighbour callbacks/survival,
контейнеры, крафт, броня, playerdata, остальные эффекты и зелья, mob AI, игровая логика
блок-энтити, редстоун и жидкости. Нативные RNG уже реализованы и проверяются.

## Архитектурные принципы (заимствованы у SteelMC, адаптированы)

1. **Игровой тик — синхронный, одиночный поток** (как ваниль). Chunk gen, lighting,
   сжатие/отправка пакетов, сохранение — вне main tick (параллельно).
   Это даёт ванильную детерминированность + масштабируемость. НЕ Folia (экспериментально).
2. **Worldgen — chunk pyramid** (12 стадий: Empty → Structure Starts → … → Full),
   зависимости свежего Full: 23×23 → 7×7 → 5×5 → 3×3 → 1×1. Нативные графы
   generation/loading, прямые и накопленные радиусы теперь захвачены для 26.1;
   их смысл и ограничения — в [feature-scheduling.md](feature-scheduling.md).
   `GenerationWorld` уже сохраняет status-aware чанки и межчанковые эффекты между
   запросами серверного `World`. Ещё нужны сохранение/восстановление графа,
     более широкие нативные трассы, полный набор настроек SPAWN и реальная конверсия FULL.
3. **Детерминированность** — проверять точное поведение на нативных захватах:
   - сохранять порядок RNG, biome ties и обхода коллекций, влияющий на результат;
   - сопоставлять cross-chunk features при одинаковой истории запросов и потоков;
   - сначала захватить реальный порядок FEATURES: радиус записи и локальный обход
     X/Z не доказывают глобальный порядок или независимость результата от запросов.
4. **RNG** — реализовать `java.util.Random` (48-bit LCG, seed semantics) в Rust 1в1,
   чтобы parity была достижима. Плюс Paper-патчи, фиксящие RNG-manipulation дыры.
5. **Свет** — параллельный движок (Starlight/ScalableLux-подход), chunk-local с
   координацией перекрытий через ownership.
6. **Редстоун** — сначала ванильная логика (с её полезными багами, как SteelMC),
   затем Alternate Current как оптимизирующий слой (отключаемый), не меняющий результат.
7. **Плагины** — native Rust API (первичный) + JVM-мост для **Bukkit API** (стабильный
   слой, не NMS — NMS обфусцирован и меняется каждую версию). Быстрая загрузка 100+
   плагинов — ленивая инициализация + кеш + параллельная загрузка jar.

## Дорожная карта (фазы)

- **Phase 0 — фундамент (сделано):** net/join/чат/команды/генерация v1/сохранение/TPS/консоль.
- **Phase 1 — мир 1в1:** стадийный worldgen (pyramid), block-for-block parity suite
  (7500 чанков, 2500/измерение, как SteelMC). Начать с Overworld noise+surface+features.
- **Phase 2 — игрок-физика:** коллизии (AABB), гравитация, движение, вода/лава задержки,
  ломка/установка блоков, инвентарь (вкладка, стеки, слоты).
- **Phase 3 — игрок-состояние:** голод/насыщение, здоровье/урон/смерть/респаун,
  эффекты (статус-эффекты), зелья, опыт/уровни, атрибуты.
- **Phase 4 — свет:** sky/block light, параллельная пропагация, пересчёт при изменении блоков.
- **Phase 5 — энтити:** спавн (ванильные правила), mob AI (путь, цели, «ванильный интеллект»),
  дроп, item entity, despawn, взаимодействие.
- **Phase 6 — блок-энтити + редстоун:** сундуки/печи/воронки (hopper-оптимизации Paper),
  редстоун (ванильный → Alternate Current).
- **Phase 7 — жидкости + мир-системы:** разлив воды/лавы, тикающие блоки, farm-проверки
  (оптимизации Paper/SparklyPaper: ленивые moisture-проверки).
- **Phase 8 — детерминизм + RNG:** Java Random 1в1, детерминированные hash-коллекции,
  seeded-тесты «одинаковая функция → одинаковый результат».
- **Phase 9 — мета-системы:** gamerule (актуальный набор), advancements, datapack/functions,
  dimensions (nether/end), playerdata (NBT).
- **Phase 10 — платформа плагинов:** native API (стабилизировать) + JVM-мост → Bukkit API,
  параллельная загрузка 100+ jar, event bridging.

## Тестовая стратегия (parity)

Для каждой перенесённой механики — **искусственная среда** (isolated test harness):
1. Вызвать оригинальную функцию/механику ванили в независимом probe и сохранить эталон.
2. Реализовать в Rust.
3. Запустить обе на одинаковых входах (seed, состояние, вход).
4. Сравнить результат: идентичен (или документированное расхождение/улучшение).
5. Прогнать в CI + parity-suite (для мира — block-for-block по 7500 чанков).

## Оптимизации Paper, которые переносим сразу в натив

- Moonrise: Entity Activation Range 2.0 (не тикать далёких/неактивных мобов).
- Incremental chunk & player saving (не блокировать тик записью на диск).
- Optimize Hoppers (skip events без слушателей, cooldown-when-full, меньше клонирования).
- Alternate Current redstone (directed update graph, -95% block updates).
- Optimize EntityScheduler ticking (не итерировать всех энтити ради пустого планировщика).
- Ленивые moisture-проверки ферм (SparklyPaper) — проверять только при попытке роста.
- RNG-manipulation фиксы (overstacked item filter и т.п.).
