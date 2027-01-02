# Подготовка 26.3 и перенос полезных решений — 9 ноября 2026

**Default runtime переключён на 26.3 / protocol 777 / data 5023** (CLI без флагов
открывает `world-26.3` и отклоняет старые 26.2-миры). Legacy 26.2 доступен явно
через `--protocol 26.2 --world world-26.2`. Поддержаны параметры density/noise
26.3. Полное совпадение мира за пределами записанной истории и часть кодеков
компонентов ещё требуют работы. [Проверка Java-клиентом](#java-client-263) ·
[Установка и разрушение сундуков](#chest-edit) · [Граф чанков](#chunk-graph) ·
[Урон выпавшим предметам](#item-damage) · [Каталог предметов](#item-catalog) ·
[Броски и смерть](#player-drops) · [Течение воды и лавы](#item-flow) ·
[Правила мира](#game-rules) · [Погода](#weather).

<a id="weather"></a>
## Погода

Оператор или консоль могут задать `/weather clear`, `/weather rain 30s` или
`/weather thunder 1d`. Число без суффикса или с `t` задаёт тики, `s` — секунды,
`d` — игровые дни. Длительность округляется до ближайшего тика, минимум — один.
Без длительности сервер выбирает интервал из диапазона Java для этого режима.

`/gamerule advance_weather false` останавливает таймеры. Интенсивность дождя
и грозы продолжает меняться на 0,01 за тик. При входе и возрождении клиент
получает текущую погоду. Сохранение содержит таймеры, флаги и состояние
отдельного генератора случайных чисел. После загрузки интенсивность восстанавливается
по флагам Java. Старые сохранения без погодных данных начинают с ясного неба.

[Эталон](../crates/bcore-protocol/data/weather_26_3.json) получен
[Java-пробой](../scripts/migration-26.3/WeatherReference.java) в двух запусках
каждой версии. Проверяем 45 команд, 300 тиков, порядок и содержимое 455 пакетов на версию
и четыре комбинации флагов при запуске. TCP-тест проверяет права, двух игроков,
паузу грозы, перезапуск и прояснение. Удары молний, накопление снега, замерзание
воды и влияние осадков на сущности пока не реализованы. Отдельный генератор
не гарантирует совпадения расписания осадков с произвольным миром Java.

<a id="game-rules"></a>
## Правила мира и время

Оператор и консоль могут читать и менять 58 правил: 47 логических и 11 целочисленных.
Например, `/gamerule keep_inventory` показывает значение, а
`/gamerule minecraft:keep_inventory true` включает сохранение инвентаря.
Сервер применяет команды на игровом тике в порядке поступления и повторно
проверяет права игрока. Повторная установка того же значения в 26.3 возвращает
`commands.gamerule.not_set`, в 26.2 — `commands.gamerule.set`.

Сейчас 15 правил влияют на сервер или клиент:

- `advance_time` управляет часами Overworld и End. Во время паузы возраст мира
  растёт, а `/time set` меняет только время Overworld.
- `advance_weather` управляет погодными таймерами.
- `send_command_feedback` управляет подтверждениями команд игрока. Ошибки
  и личные сообщения остаются видимыми. Для `/weather` это правило также
  управляет уведомлениями других операторов, а `log_admin_commands` — выводом
  команды игрока в консоль. Последнее правило пока подключено только к погоде.
- `immediate_respawn`, `limited_crafting` и `reduced_debug_info` передаются
  клиенту при входе и при изменении. Полной системы крафта пока нет.
- `keep_inventory` и `show_death_messages` управляют сохранением вещей и опыта
  при смерти и публикацией сообщения о смерти.
- `natural_health_regeneration`, `drowning_damage`, `fall_damage`, `fire_damage`
  и `freeze_damage` действуют в реализованных механиках выживания.
- `block_drops false` отключает награду за добычу блока. Содержимое сундука
  по-прежнему выпадает, последовательность случайных чисел мира сохраняется.

Остальные 43 значения можно изменить и сохранить. Их игровые эффекты ещё не подключены.
Каталог, примеры команд, пакеты и типы NBT сверяются с
[данными Java обеих версий](../crates/bcore-protocol/data/game_rules_26_3.json).

Файл `bcore-game-rules.dat` в корне мира содержит gzip NBT: `DataVersion`,
`data` с ключами `minecraft:` и `bcore` с идентификаторами мира, сложностью, погодой и часами.
Если файла нет, используются начальные значения. Чужой или повреждённый файл
препятствует запуску. Изменения настроек попадают в общий журнал сохранения
с чанками, профилями и предметами. Ход часов отдельно сохраняется каждые
200 тиков и при штатной остановке.

[Java-клиент 26.3](metrics/game-rules-26_3.json) вошёл в мир после остановки
сервера на экране смерти. После ручного возрождения и повторной смерти
с `immediate_respawn true` у игрока осталось 13 хлеба и 8 уровней опыта.
На земле предметов не было, время Overworld осталось на отметке 18000.

<a id="item-flow"></a>
## Движение выпавших предметов в воде и лаве

Течение действует на выпавший предмет до движения и после столкновений и
сопротивления. По каждой жидкости суммируются направления в порядке X, Y, Z.
На мелководье вклад зависит от наибольшей глубины, достигнутой к моменту
обхода клетки. Для подбора высоты поверхности учитывается блок над жидкостью,
для уклона — собственная высота жидкости. На стыке сред сначала действует
вода, затем лава. При отсутствии соседней колонки сервер пропускает проверку
течения, не запрашивая генерацию.

В [сравнении с Java](../crates/bcore-protocol/data/item_flow_26_3.json) проверены
свойства всех 32 366 состояний 26.2 и 35 723 состояний 26.3. В каждой версии
24 состояния дают падающую жидкость, включая восемь залитых водой медных решёток.
В 26.2 проход к жидкости ниже края зависит от `blocksMotion`, в 26.3 — от тега
`minecraft:blocks_fluid_flow`. У стенки из смоляного кирпича без соединений
и столбика это меняет направление в 32 из 531 проб, а также две траектории.
Rust сверяется с результатом своей версии. Допуск для векторов — `1e-15`,
для координат, скоростей и расстояния падения — `1e-12`. На каждой версии
проверены 50 траекторий, 694 тика и два сохранения с продолжением движения.

В TCP-тесте два игрока получили одинаковые координаты и скорость предмета.
После перезапуска предмет с тем же UUID продолжил двигаться до стены, где
игрок его подобрал. Сценарий выполнен для воды и лавы на 776 и 777. В
[клиенте 26.3](metrics/java-client-26_3-item-flow.json) три единицы хлеба в воде
сместились с X = 4,5 до 7,875, три незеритовых слитка в лаве — с 9,5 до 12,875.
После перезапуска игрок с огнестойкостью подобрал все шесть предметов. На земле
ничего не осталось. Два сервера завершились с кодом 0, все 25 колонок совпали
побайтно с исходными. Во всех 22 окнах зафиксировано 20 TPS. Стенд ограничен
одним игроком и радиусом 2. Проверены заранее заданные уровни жидкостей в
Верхнем мире. Разлив, запланированные тики жидкости, ускоренная лава Нижнего
мира и воздействие течения на игроков остаются открытыми.

<a id="player-drops"></a>
## Броски, смерть и возрождение

В обеих версиях предмет при броске появляется на 0,3 блока ниже глаз. Направление
зависит от поворота игрока, начальная высота учитывает приседание. При ручном
броске поле `Thrower` хранит UUID офлайн-профиля. Подобрать стек после задержки
в 40 тиков может и другой игрок. Переполнение при закрытии меню и разброс при
смерти оставляют `Thrower` пустым.

Две JVM каждой версии воспроизвели [420 начальных состояний](../crates/bcore-protocol/data/player_drop_26_3.json),
семь серий бросков, семь смертей с семью стеками, шесть проверок проклятия,
шесть сохранений с загрузкой и 60 пакетов появления. Координаты, вертикальная
скорость и все компоненты разброса при смерти сверены побитно. Горизонтальные
компоненты направленного броска сверены с допуском `1e-16` из-за различий
`Math.sin` и `Math.cos` с математической библиотекой платформы. В пробе 777
отправка анимации руки подтверждается локально.

BCore выделяет каждому профилю отдельный `LegacyRandom`. Начальное состояние
зависит от сида мира и UUID. Бросок и переполнение расходуют по четыре значения
`next_float`, разброс при смерти — по два на стек. Остальные действия игрока
и генерация мира этот поток не используют. При одинаковом начальном состоянии
пробы проверяют и следующее значение `nextLong`. В профиле после первого
броска появляется 48-битное `bcore.drop_random`. Оно попадает в общий журнал
с предметами. При возврате к прежним сборкам новые поля могут помешать загрузке.

При смерти порядок такой: панель быстрого доступа, основное хранилище, вторая
рука, затем остаток курсора. Проклятие утраты в `minecraft:enchantments` снимает
предмет из слота до проверки вместимости списка сущностей. Хранимые чары книги
сохраняются. При лимите 1024 сущностей оставшиеся стеки остаются у игрока.
Инвентарь наблюдателя сохраняется целиком. Броня и правила `keepInventory`
остаются открытыми.

В [проверке creative](../crates/bcore-protocol/data/creative_drop_26_3.json)
обработчик Java получил 90 запросов, создал 77 предметов и дал одинаковое
продолжение генератора на 776 и 777. Проверены семь пакетов каждой версии.
Отрицательные номера слотов означают бросок нового стека. В BCore действуют
проверки готовности, режима, версии каталога, размера и наличия чанка. В 776
сохранён фильтр допустимых типов. Счётчик соединения увеличивается на 20 при
допущенном запросе, уменьшается на 1 за игровой тик и при значении от 1480
отклоняет следующий запрос. Пустой стек расходует лимит, генератор остаётся
на месте. По TCP два клиента видели один и тот же стек хлеба; повреждённая
кирка с `damage=41` прошла только в 777. Семь камней в руке остались у игрока.
Ещё 18 прерываний процесса проверили восстановление броска и состояния генератора
при неизменных слотах.

В [официальном клиенте 26.3](metrics/java-client-26_3-player-drops.json) игрок
выбросил одну единицу хлеба из 13. После перезапуска восстановились UUID стека,
`Thrower` и 12 единиц хлеба в профиле. Игрок подобрал хлеб, выбросил все 13
через Ctrl+Q и снова подобрал. После добавления 7 яиц и 4 брёвен тополя команда
`kill` оставила три стека без `Thrower`. Игрок возродился и подобрал все 24
предмета. Итоговый список на земле пуст. Исходные 25 BCC совпали побайтно;
при переходе в соседний чанк загрузились пять новых колонок. В 24 окнах измерения
сервер показал 20 TPS при радиусе 2 и одном игроке.

## Блокировки и личные сообщения

Оператор и консоль могут выполнить `/ban <имя> [причина]`, `/banlist [страница]`
и `/pardon <имя>` или `/unban <имя>`. Список выводится по 20 записей.
Блокировка действует на имя без учёта регистра ASCII. Сервер отключает
совпадающие сеансы, проверяет имя до чтения профиля и повторяет проверку
перед регистрацией после конфигурации. В `banned-players.json` внутри мира
хранится JSON-объект с именами и причинами. При ошибке замены файла сервер
сохраняет прежний список в памяти. В offline-режиме игрок может сменить имя.

Команды `/msg`, `/tell` и `/w` отправляют системное сообщение адресату
и подтверждение отправителю. Если несколько имён отличаются только регистром,
требуется точное написание. Журнал команд игрока не сохраняет аргументы.
Сообщения передаются по обычному соединению offline-сервера без шифрования.

Для `a9c975c` проверены четыре теста, включая TCP на 776 и 777: отключение,
чтение списка, отказ во входе с причиной, повторный вход после `/pardon`
и отсутствие личного сообщения у третьего клиента. На каждой версии отдельно
запущены три процесса: блокировка, проверка после перезапуска и снятие, затем
проверка пустого списка. Все шесть завершились с кодом 0. SHA-256 сервера:
`2c1804f260e260a4e90c0b4d5e85e5f405211d9ac90420c98be502af46fcffd6`.

<a id="poplar"></a>
## Освещение и блоки тополя

В [каталоге 26.3](../crates/bcore-worldgen/data/lighting_catalog_26_3.json)
собраны излучение, ослабление света, формы граней, опора для снега и флаги
обновления для 35 723 состояний. Две JVM каждой версии воспроизвели свои
данные. Номера форм граней изменились, поэтому скрипт сравнивает геометрию
и матрицу перекрытия всех 55 форм. Совпали свойства всех 32 366 общих
состояний и климат 66 общих биомов. Для `dappled_forest` базовая температура
равна 0,6, осадки разрешены. Тест на границе чанков проверяет, как непрозрачный
блок перекрывает свет от светокамня и неба и как оба уровня восстанавливаются.

В 777 можно ставить и добывать доски, бревно, древесину и оба обтёсанных
варианта тополя. [Нативная проверка](../crates/bcore-protocol/data/poplar_26_3.json)
охватывает все шесть граней для каждого предмета: 30 пакетов и 13 состояний.
Твёрдость равна 2, при добыче рукой выпадает один такой же блок. В TCP-тесте
игрок поставил бревно на западную грань. После перезапуска сервер сохранил
ось X, а два запроса завершения добычи дали один предмет. Установка табличек,
полки и обработка топором остаются открытыми.

[Java-клиент 26.3](metrics/java-client-26_3-poplar.json) поставил вертикальное
бревно на камень в `(6, 65, 6)`. После перезапуска игрок добыл его рукой
и подобрал. В обоих запусках изменился один из 25 файлов BCC. Состояние
в нём сменилось с 167 на 0, в профиле остался один предмет, на земле — ноль.
Все 17 окон показали 20 TPS. Это проверка маленького сохранённого мира.

<a id="item-catalog"></a>
## Каталог предметов и перенос между хранилищами

Протокол 777 использует собственные определения 1658 предметов с учётом
`air`, 236 тегов и 122 типов компонентов. В 26.2 осталось 1537 предметов.
У 1465 общих ключей изменились сетевые номера. Сервер выбирает каталог при
открытии мира, сохраняет строковые ключи в NBT и отклоняет несовместимые
предметы при загрузке профилей, выпавших стеков и сундуков.

Две JVM каждой версии дали одинаковые результаты. Для каждого непустого типа
проверены шесть пакетов: инвентарь, creative, курсор, слот контейнера,
метаданные сущности и клик. С отдельным кликом 777 это 19 159 образцов.
Ещё 106 пакетов проверяют вложенные предметы, включая украшенные горшки.
В creative длина каждого добавленного компонента внешнего стека записана
явно. В стеке курсора и во вложенных шаблонах такого префикса нет.

Из 121 нового предмета 100 складываются по 64, 19 по 16 и два по одному.
Creative принимает 118 новых типов без патчей. `poplar_sign`,
`poplar_hanging_sign` и `poplar_shelf` можно получить через `/give`.
Установка этих блоков и импорт произвольных патчей из creative остаются
открытыми. Для пяти из 58 таблиц сундуков нужны карты и поиск структур.

Для семи компонентов сервер принимает значения из пакета creative:
износ, обычные и сохранённые чары, инструмент, базовое зелье, эффекты
подозрительного рагу и уровень зловещей бутылочки. Две JVM каждой версии
подтвердили [14 пакетов](../crates/bcore-protocol/data/creative_patch_26_3.json).
TCP-тест 777 проверяет отказ в режиме выживания, ответ для каждого из семи
слотов в creative и содержимое профиля после перезапуска. В 776 сохранён
прежний фильтр допустимых типов предметов. Удаление компонентов, встроенные
определения инструментов, пользовательские цвета и эффекты зелий не принимаются.
Лимиты входного пакета BCore: 4096 байт на компонент и 32 эффекта рагу.

В TCP-тесте два игрока разделили 13 синих подушек. После перезапуска шесть
остались в сундуке, семь сохранили UUID на земле и были подобраны один раз.
В [Java-клиенте 26.3](metrics/java-client-26_3-item-catalog.json) проверен
другой сценарий. Игрок положил лодку в двойной сундук, выбросил 13 подушек
и оставил в инвентаре 64 доски. После перезапуска он подобрал подушки
и забрал лодку. В профиле сохранились все 78 предметов. При первой остановке
изменились два файла BCC из 25, при второй — только `c.1.0.bcc`.
[Команды для повторной проверки](../scripts/migration-26.3/README.md#item-catalogs-and-nested-stacks).

## Подлинные данные 26.3

Официальный manifest Mojang подтвердил релиз. Проверены metadata SHA-1,
размер/SHA-1 bundle, внутренние SHA-256, версия и библиотеки. Серверный JAR:

`a362163eec5d1612d520772bc16e5b39c09e3b234fdc045f56bf544284ee8ae6`

| Поле | 26.2 | 26.3 |
|---|---:|---:|
| Protocol | 776 | 777 |
| Data version | 4903 | 5023 |
| Состояния блоков | 32366 | 35723 |
| Блоки | 1196 | 1286 |
| Предметы | 1537 | 1658 |
| Биомы | 66 | 67 |
| Типы сущностей | 158 | 161 |

Runtime-реестры извлечены Java-пробой и сопоставлены с независимым `datagen
--reports`. Все старые состояния сопоставились по имени и полному набору
свойств, но **32339** получили другие ID. Добавлен `dappled_forest`; изменились
также biome/entity/item/component IDs. Это требует обновления данных и codecs,
а не только version string.

Новый загрузчик учитывает изменения API пакетов: `VanillaPackResources` больше
не является `PackResources`; для серверных данных нужен `fullResources()` в
`MultiPackResourceManager(SERVER_DATA, ...)`. Полный список `WORLD_REGISTRIES`
загружается вместе с тегами. `asResourceManager()` в этом JAR использует
`CLIENT_RESOURCES`, что подтверждено `javap` и не подходит для этой пробы.
Две неуспешные попытки сохранены рядом с успешной.

Получены отдельные данные `registries_26_3.json`, `biome_parameters_26_3.json`,
`vanilla_worldgen_26_3.json`, Rust constants и карта состояний. На первом этапе
они проверялись отдельно. Сейчас сервер использует их по умолчанию. Эталоны
26.2 сохранены без изменений.

Сохранённые versioned paths:

- `crates/bcore-registry/data/registries_26_3.json` и `generated_26_3.rs`;
- `crates/bcore-registry/data/state-mapping_26_2_to_26_3.json`;
- `crates/bcore-worldgen/data/vanilla_worldgen_26_3.json` и
  `biome_parameters_26_3.json`.

Сохранения 26.2 требуют явного выбора совместимой версии сервера.

## Что взято из изучения аналогов

Закреплены и изучены исходники:

| Проект | Revision | Лицензия |
|---|---|---|
| [SteelMC](https://github.com/Steel-Foundation/SteelMC/tree/10a99356fd2514642db443704fde4c44254cddd0) | `10a99356fd2514642db443704fde4c44254cddd0` | AGPL-3.0-or-later |
| [Horizon](https://github.com/horizon-rust/horizon/tree/e2a17164caea0c16f8d4cbb39488a04d2990d306) | `e2a17164caea0c16f8d4cbb39488a04d2990d306` | MIT, с third-party notices |
| [Tuff](https://github.com/brenfwd/tuff/tree/41e75f951375cee0622aca7b12a1d98a7fe76ae6) | `41e75f951375cee0622aca7b12a1d98a7fe76ae6` | AGPL-3.0-only |

В BCore реализован собственный вариант **плотного кэша метаданных доступа**,
архитектурный образец — [SteelMC WorldGenRegion](https://github.com/Steel-Foundation/SteelMC/blob/10a99356fd2514642db443704fde4c44254cddd0/steel-core/src/worldgen/region.rs#L392-L461).
Кэш строится на одну стадию и содержит доступный/допустимый статус, признак
read-only и право записи. Повторные обращения к соседям больше не выполняют
те же поиски в деревьях метаданных. Успешное чтение уже существующего чанка
также выполняет один поиск вместо `contains_key` плюс повторный поиск.

Кэш ограничен 289 позициями текущего dependency envelope. Он не держит копии
чанков и не изменяет RNG, порядок источников, canonical storage, сохранение
или блокировки. За пределами окна сохраняется точная диагностика. Тесты
сравнивают решения с прежним алгоритмом для всех статусов, пропущенных соседей,
границ координат, converted chunks и смены источника с накопленными эффектами.

**Это ещё не вынос тяжёлого террейна из-под общего lock.** Workspace-проверка
прошла: **949 passed / 0 failed / 4 ignored**, 72 suites. В том числе прошли
398 worldgen unit tests и новые дифференциальные проверки метаданных доступа.
Скорость проверена отдельно от workspace-проверки, на сохранённых бинарниках.

Выполнено десять чередующихся пар (20 свежих процессов, один прогрев и один
измеряемый batch на процесс) на одинаковом six-chunk FEATURES history с seed
846692123413862008. Полные значения чанков/coverage и повторные снимки соседей
совпали во всех десяти парах. Медианный baseline/candidate ratio — **1,0125268×**,
выигрыш в **6 из 10** пар, диапазон **0,900624…1,071662×**. **Убедительное
ускорение всего генератора не установлено**. Кэш сокращает повторные поиски
метаданных; эти результаты не являются заявлением о приросте TPS или скорости
в сравнении с Java. Сопоставление остаётся внутренним same-schema Rust-проверочным
workload; новый native parity или TCP-flight прогон здесь не выполнялся.
Чужие модули целиком не скопированы, лицензия BCore не изменена. Для будущих
прямых AGPL-переносов нужно сохранить notices и выполнить соответствующие
условия распространения исходников.

Исходники аналогов действительно содержат поведение животных: у SteelMC и Tuff
есть цели коровы и взаимодействие с ведром; у Horizon — goal arbitration и
подключённый creature tick. Это исправляет прежнее чрезмерно общее утверждение
«животных у них нет». Полнота всех видов и переносимость в tick/physics/storage
BCore из этого не следуют. Например, генерационный SPAWN в изученном SteelMC
ещё пуст, а поддержка загрузки сущностей ограничена зарегистрированными типами.

## Артефакты и воспроизведение

- `target/migration-26_3-prepare-20261109-01/`: исходные manifests, JAR receipts,
  сравнение архивов, Java и private-input manifest.
- `target/migration-26_3-core-20261109-03/`: успешная проба 26.3, helpers, команды,
  реестры и reports; attempts 01/02 содержат причины отказов.
- `target/migration-26_2-core-20261109-01/`: свежий baseline того же capture pipeline.
- `target/migration-26_3-project-20261109-02/`: проверенные staged-данные и hashes.
- `target/region-cache-check-20261109-01/`: fmt/workspace/server/benchmark — exit 0;
  516 сборочных source inputs и 2787 текущих private files не изменились.
  SHA-256 сервера: `41b9048caf33effedc04e7f9691e6fd44567783d9f0c7eba0665a2360b7f85b7`.
  Source archive: `3de97380225be5aad9448cc280312b7eb24e9fbbfef443b8a41221d2feefc19b`.
- Переносимые проверки migration-26.3: **7 passed**; README renderer: **4 passed**,
  7 существующих evidence-backed SVG сверены. Полный Aislop scan недоступен:
  исполняемый файл отсутствует; отсутствие hook-ошибок не считается scan.
- Инструменты: [scripts/migration-26.3](../scripts/migration-26.3/README.md).
- [Машиночитаемый итог](metrics/migration-26_3-preparation-2026-11-09.json):
  идентичности JAR/registry/binaries, результаты и все десять timing ratios.
- [Свежий matched audit](metrics/migration-26_3-audit-2026-12-23.json):
  26.2/26.3 native captures, 137 packet-ID changes and concrete density schema
  examples.

Аудит таблиц packet ID выявил **137 изменений**; одинаковые ID не доказывают
неизменность codecs. Изменён и density input: `firstOctave/amplitudes` заменены
на `base_octave/base_amplitude/amplitude_modifiers`, `flat_cache` — на `cache`,
а `y_clamped_gradient` — на `gradient` с осью. Старый парсер нельзя включить
на новых данных простым изменением version string.

## Protocol 777: каталог, codecs и native round trip — 23 декабря 2026

Реализован отдельный staged-слой protocol 777, не меняющий активный 26.2 path:

- `crates/bcore-protocol/src/protocol.rs` загружает полные native-каталоги
  `packets_26_2.json` (256 записей) и `packets_26_3.json` (260 записей) с
  pinned SHA-256, проверкой непрерывности ID и типизированными `WireIds`.
  Между версиями подтверждено **137** изменённых/добавленных packet ID.
- `crates/bcore-protocol/src/protocol_26_3.rs` добавляет codecs для handshake,
  login hello/success, configuration known packs, play login, `player_position`,
  `accept_teleportation`, `chunk_batch_received`/`finished`. Обнаружены и
  зафиксированы реальные schema-изменения 26.3: `player_position` теперь несёт
  `PositionMoveRotation` (позиция, delta, rotation и Relative set), а
  `accept_teleportation` — id + позицию + rotation (33 байта), а не только id.
- `scripts/migration-26.3/capture_bootstrap.py` запускает проверенный vanilla
  сервер 26.3 и снимает настоящие handshake/login/configuration/play frames.
  Новые fixtures: `config_packets_26_3.bin` (37 frames, 32 registry_data),
  `play_packets_26_3.bin` (38 frames, 9 chunks первого batch) и
  `login_success_26_3.bin`; hashes закреплены в
  `crates/bcore-protocol/data/protocol_26_3.json`.
- В InstaBox `bcore-tests`: `bcore-protocol` **212 lib tests passed** и
  integration test `native_26_3_handshake_configuration_and_play_round_trip`
  **1 passed**; всего `0 failed`. Native TCP round trip проходит handshake 777 →
  login → configuration replay (select_known_packs 0x0f, 32 registry_data,
  finish) → play login → player_position → accept_teleportation →
  chunk batch. Активный runtime всё ещё 26.2; 26.3 handshake пока fail-closed.

Дополнение по chunk wire codec: добавлен staged
`crates/bcore-protocol/src/chunk_26_3.rs` для `level_chunk_with_light` (ID 46):

- global palette шириной **16** бит для 35 723 block states и **7** бит для
  67 биомов;
- 26.3 изменил light masks с long-массивов на `BitSet` byte arrays
  (`ByteBufCodecs.BIT_SET`: varint длина + little-endian байты);
- `remap_biome_26_2_to_26_3` в `bcore-registry` сопоставляет все 66 биомов по
  ключу (58 ID сдвинулись из-за нового `minecraft:dappled_forest`);
- decoder проверяет структуру и ID всех **9** native 26.3 chunks из
  `play_packets_26_3.bin`; encoder проходит round-trip для flat и direct
  (300 states / 20 biomes) колонок. В InstaBox: **215 lib tests**,
  `protocol_26_3_roundtrip` и `chunk_26_3_native` — `0 failed`.

## Отдельный 26.3 runtime path: BCC admission и live join — 23 декабря 2026

Активный runtime по умолчанию всё ещё 26.2, но добавлен отдельный запускаемый
26.3 путь (`--protocol 26.3`, отдельный мир по умолчанию `world-26.3`):

- `ChunkStoreVersion::V26_3` / `ChunkStore::at_26_3` / `open_shared_server_26_3`:
  BCC-файлы и `bcore-world.json` пишутся с 26.3 identity (`data 5023`,
  `protocol 777`, fingerprint 26.3); palette block states и biomes, tick targets
  и feature state ranges конвертируются через authenticated mapping. Существующий
  26.2 мир отклоняется (`WorldVersionMismatch`), а 26.2 store отклоняет 26.3
  chunks/world. Внутренний `ChunkColumn` worldgen пока остаётся в 26.2 IDs и
  переводится на границе BCC/wire.
- `World::version()` выбирает 26.3 `level_chunk_with_light` payload для 26.3
  store; реально сгенерированный chunk сохраняется в 26.3 BCC, перечитывается
  после restart и декодируется `chunk_26_3::decode_payload_26_3`.
- `server::run_with_state_26_3` принимает только protocol 777, отдаёт status
  26.3/777; `join_26_3` проходит handshake → login → native 26.3 configuration
  replay → play login → spawn position → 26.3 chunk batches и обрабатывает
  accept_teleportation/movement/ping/chunk-batch keepalive. Live TCP тест
  `protocol_26_3_server_join` подтверждает join и реальный chunk stream на
  свежем 26.3 мире.
- Общая логика подключена через `protocol_stream::Stream26_3` и
  `GameStream`: `join_26_3` теперь регистрирует игрока в `SharedServer` и
  использует общие `send_join_state`/`announce_join`/`stream_initial_chunks`/
  `play_loop`. Исходящие 26.2 frames переводятся в 26.3 по packet ID, включая
  remap block-state ID в `block_update`; входящие 26.3 frames переводятся
  обратно, а 33-байтовый `accept_teleportation` редуцируется к teleport id для
  общего handler. Live тест проверяет player presence (`player_count`,
  `player_names`), исходящий `player_chat` после сообщения и ответ
  `system_chat` на `/list`.
- Пока это отдельный staged path: полная 26.3 worldgen-семантика
  (base_amplitude/density) не завершена, а часть 26.2-state/item codecs
  (creative inventory/item components) требует отдельного 26.3 remap; в
  InstaBox: **218 lib tests**, полный workspace `0 failed`.
- Добавлены authenticated item/entity-type remap'ы (`ITEM`: 1465 из 1537 старых
  ID сдвинулись; `ENTITY_TYPE`: 125 из 158) и translation в `Stream26_3`:
  `add_entity` remap'ит entity type, `set_player_inventory` и `set_equipment`
  remap'ят item ID в outbound, `set_creative_mode_slot` — обратно inbound.
- **Default в `bcore` теперь 26.3**: без `--protocol` выбирается protocol 777 и
  мир `world-26.3`; `--protocol 26.2` остаётся legacy opt-in с `world-26.2`.
  Control API `/health` сообщает версию из реального world identity.

После проверок удалены `target/build` и побайтно проверенный expanded baseline:
**8297830721 bytes (около 7,73 GiB)**. Сохранены и сверены 438 файлов выбранных
artifact/runtime roots, включая сервер, оба benchmark binaries, исходные архивы,
native JAR/Java, команды и результаты. Все 2787 текущих private files неизменны.
Receipt: `target/retained-artifact-cleanup-20261109-01.json`. Повторная компиляция
потребуется только при следующих изменениях; готовые binaries остаются доступны.

При начале работы `target/` был пуст, а 33 tracked-файла отсутствовали.
С разрешения пользователя они восстановлены из `ae3ac77`. В закреплённом Rust
также отсутствовали cargo/rustc; восстановлен тот же `nightly-2026-08-21`, без
переключения проекта на иной компилятор. Старые benchmark binaries из октябрьских
отчётов в этой сессии недоступны, поэтому нужен свежий baseline.

## Незавершённые границы

1. Native 26.3 bootstrap и protocol 777 round trip — выполнены для staged
   каталога/codecs; остаётся включение 777 join/config/play в живом сервере.
2. Активация 26.3 registry/chunk encoder/state bindings и семантики
   генерации/loot.
3. BCC admission и gameplay-проверки с новым fingerprint, отдельный новый мир
   26.3 (старые 26.2 миры должны отклоняться).
4. Тяжёлые terrain jobs вне state lock с проверкой зависимостей и наблюдаемого
   порядка biome/source effects.
5. Сущности/ИИ, контейнеры, physics, survival, другие измерения и Java-мост —
   отдельные ещё незавершённые части ядра.

Готовность этих частей не следует из количества строк чужого проекта, наличия
реестров или единичного замера TPS. Результаты каждой новой проверки записываются
отдельно от исторических 26.2 checkpoints.

## 26.3 noise and density parity (23 December 2026)

The staged 26.3 worldgen bundle now has versioned noise and density loaders
without replacing the 26.2 fixtures:

- `NoiseDefinition::from_json` accepts the 26.3 `base_amplitude`/`base_octave`/
  `octave_count`/`amplitude_modifiers`/`normalize` schema.
- `NormalNoise26_3` ports the native 26.3 two-positional-factory octave seeding,
  `0.5` normalization, `1.0181268882175227` second-layer frequency and float
  accumulation. Five samples of `minecraft:continentalness` match the native
  Java helper for seed `846692123413862008` within `1e-6`.
- `density::parse_json_26_3` / `parse_router_26_3` / `evaluate_26_3` use the
  staged 26.3 assets and noise registry. They support 26.3 `sub`, `div`,
  `negate`, `beardifier`, `distance_to_point`, `slice`, `find_top_surface`,
  `noise` `shift_x`/`shift_z`, `cache`, `gradient`, `interpolate` cell sizes
  and the new function names.
- All 55 staged 26.3 density documents and all seven noise-settings routers
  parse. Native `RandomState.sampleBlockValueUncached` reference values for the
  eight overworld router fields at eight coordinates (64 values) match the Rust
  evaluator within `1e-4`; terrain climate fields match within `1e-4`.
- Native reference helpers are retained in
  `scripts/migration-26.3/NoiseReference.java` and
  `scripts/migration-26.3/DensityReference.java` with their Python runners.
- InstaBox `bcore-worldgen` release suite passed (`0 failed`), and the new
  `normal_noise_26_3_matches_the_native_reference_values`,
  `parses_all_staged_26_3_density_documents`,
  `staged_26_3_router_matches_native_reference` tests cover this slice.
- The staged 26.3 graph (`VanillaGraph::load_26_3`) now uses the 26.3
  `biome_parameters_26_3.json` rows and a 67th internal biome ID for
  `minecraft:dappled_forest` without renumbering legacy 26.2 IDs. Twenty quart
  biome samples from the native 26.3 `MultiNoiseBiomeSource` match the Rust
  staged graph exactly (`staged_26_3_biomes_match_native_reference`), with the
  native reference retained in `BiomeReference.java` / `run_biome_reference.py`.

The staged 26.3 graph now also parses the 26.3 material-rule tree (all 42
`material_rule/*` assets, including `ore_vein`, `condition`, `sequence`,
`bandlands`, anchor-based gradients and 3D noise thresholds) and exposes a
`WorldgenVersion::V26_3` generator/`GenerationWorld::new_26_3` path. The 26.3
world store path in `World::open` selects that generator, while default
`WorldGenerator::new`/`GenerationWorld::new` remain 26.2 for historical tests.
The 26.3 bundle now also carries the 42 material rules and 8 material
conditions.

A native 26.3 captured first-batch chunk set (9 chunks, 13,824 quart biome
cells) matches the staged 26.3 worldgen biome-for-biome
(`native_26_3_captured_chunk_biomes_match_staged_worldgen`). A diagnostic full
chunk-state comparison against those native chunks shows exact agreement for
the common terrain states (for example stone 24,233/24,233, diorite
1,753/1,753, andesite 1,036/1,036, bedrock 743/743, copper ore 495/495 in one
chunk), while the remaining differences are concentrated in 26.3 feature paths
(sculk/glow lichen, ore vein variants and feature-driven cave edges) that are
still being migrated. This is a terrain/biome checkpoint, not full 26.3 FULL
chunk parity.


Full workspace release verification after the 26.3 worldgen/material-rule slice:
**985 passed / 0 failed / 4 ignored across 75 suites** in InstaBox
`bcore-tests`. The default 26.3 generator path is selected by `World::open` for
26.3 stores; default `GenerationWorld::new` remains the historical 26.2 path.


## 26.3 feature schema step (23 December 2026)

- Added a versioned 26.3 feature-document override bundle
  (`crates/bcore-worldgen/data/feature_overrides_26_3.json`) selected only
  while a 26.3 generator executes a generation stage; historical 26.2 tests keep
  the default catalog.
- Ported the 26.3 `sculk_patch_deep_dark` contract: the 26.3 feature is a
  `minecraft:sequence` of the five-field `sculk_patch` and a separate
  `simple_block` sculk-catalyst placement. Added the 26.3 `random_chance`
  placement modifier and optional legacy catalyst/rare-growth fields to
  `sculk_patch` so the 26.2 parser and fixtures remain intact.
- A 26.3-context test verifies the override is active only in the staged 26.3
  path and that the normalized sequence parses with its `random_chance` and
  `has_sturdy_face` steps. Full `bcore-worldgen` release tests pass (`0 failed`).
- The nine native 26.3 captured chunks still differ by 33,738/884,736 block
  states; the remaining differences are dominated by 26.3 carver and
  poplar/dappled-forest content rather than the sculk patch contract. The
  versioned override is the first supported 26.3 feature contract; new
  `worldgen/feature` schema types and new block states remain staged work.


### 26.3 feature ordering and dappled_forest

The 26.3 generator context now also selects a versioned 26.3 feature sorter
input (`feature_sorter_26_3.json`, extracted from the authenticated 26.3 JAR:
56 possible overworld biomes including `dappled_forest`, 67 biome feature
lists, 273 placed-feature names) and the `dappled_forest` biome feature
membership override. Existing 26.2 `possible_biomes()`/`sorter()` callers stay
on the historical 55-biome/258-feature tables outside the 26.3 execution
context. Unit coverage verifies the 26.3 sorter contains
`dappled_forest`/`trees_dappled_forest` and that membership is active only in
the 26.3 context.

The poplar/red-shrub placed features themselves are still unavailable until
the new 26.3 block states are admitted into the internal worldgen state space;
the 26.3 sorter now reports them as missing feature streams instead of silently
omitting the biome. Native 26.3 biome cells and all existing `chunk_26_3_native`
checks still pass.


### 26.3 extended state space and dappled forest content

- Captured the native 26.3 state/block/tag catalog with a reflection probe
  (`scripts/migration-26.3/FeatureCatalogReference.java` +
  `run_feature_catalog_reference.py`): 35,723 states, 1,286 blocks, 300 block
  tags, 67 biome IDs. The probe output is retained in `target/feature-catalog-26_3.json`
  on the InstaBox workspace.
- Added the extended worldgen-internal state space:
  `WORLDGEN_STATE_EXTENSION_BASE = 32366`, `WORLDGEN_STATE_COUNT = 35723`,
  `WORLDGEN_BIOME_COUNT = 67`. New 26.3 states are assigned a synthetic internal
  tail and mapped one-to-one to authenticated 26.3 IDs
  (`state-extension-26_3.json`, `remap_worldgen_state_to_26_3` /
  `remap_26_3_state_to_worldgen`). The historical 26.2 state/biome tables remain
  unchanged and the legacy boundary functions still reject 26.3-only IDs.
- Added the 26.3 feature catalog extension: all 90 new blocks, state flags/fluid/
  shape metadata, block tags and synthetic block IDs are attached to the shared
  feature catalog (`feature_catalog_extension_26_3.json`). Heightmap/runtime
  predicates and the 26.3 wire/BCC paths now handle the extended state space.
- Normalized and enabled the first new 26.3 feature contracts:
  `red_shrub` + `patch_red_shrub` and `brown_mushroom_dappled_forest`, with the
  new 26.3 `offset` (x/y/z) placement modifier. These bind to synthetic
  `minecraft:red_shrub` states and are available only inside the 26.3 context.
- Tests now cover extension state resolution/tags/support (`poplar_log`,
  `poplar_leaves`, `red_shrub`, `shelf_mushroom`), wire round-trip of extension
  states and `dappled_forest` biome through the 26.3 chunk codec, and BCC
  save/load round-trip. `bcore-worldgen` full release suite, `chunk_26_3_native`
  (4 tests) and `saved_admission` (13 tests) all pass.
- Poplar tree placement (`poplar_trunk_placer`, `poplar_foliage_placer`,
  `shelf_mushroom` decorator) and the 26.3 cave carver are still staged work;
  their block states are now representable end-to-end, but the new tree/carver
  algorithms are not yet implemented.


### 26.3 poplar trees and shelf mushroom decorator (24 December 2026)

- Ported `minecraft:poplar_trunk_placer`: samples `trunk_height_above_branches`,
  consumes the descending Fisher-Yates shuffle of all six `Direction.values`
  on every trunk layer (filtering vertical directions afterwards), samples
  `branch_amount` at the branch layer and writes side logs with the matching
  horizontal pillar axis.
- Ported `minecraft:poplar_foliage_placer`: weighted-list radius provider,
  partial rhombus rows, corner-cut selection from the initial boolean draw,
  side-hole chance RNG order, and the top-layer leaf-to-log replacement with
  X/Z axis logs. Added weighted-list support to the tree `IntProvider`.
- Ported `minecraft:shelf_mushroom` decorator for standing trees and 26.3
  fallen poplars, including removable/non-water checks, shelf-mushroom
  adjacency exclusions, age/facing state writes and standing/fallen log
  branching; added `fallen_poplar_tree` with poplar log states, brown mushroom
  and shelf-mushroom log decorators.
- Normalized the native 26.3 feature documents into the 26.2-compatible
  catalog schema: state-provider shorthand, `weighted` provider, referenced
  `minecraft:soil_beneath_tree`, `would_survive` state predicate, poplar
  configured trees/leaf-litter variants, `trees_dappled_forest`,
  `fallen_poplar_tree` and their placed features. Extended tree block/tag/
  heightmap lookups to the synthetic 26.3 state tail for `poplar_log`,
  `*_poplar_leaves`, `poplar_sapling`, `red_shrub` and `shelf_mushroom`.
- Checks on InstaBox `bcore-tests`:
  - `staged_26_3_poplar_programs_parse_and_bind_extension_states` ? passed;
  - `staged_26_3_poplar_tree_places_extension_logs_leaves_and_shelf_mushrooms`
    ? passed (poplar logs, red poplar leaves and shelf mushrooms written as
    extension states);
  - full `bcore-worldgen` release suite ? `EXIT=0` (all tests including the
    doc-test passed).
- Native 26.3 full-chunk state parity is still the remaining milestone: this
  slice makes the dappled-forest poplar content representable and executable,
  but the 26.3 cave carver and remaining feature/parity differences still need
  to be ported before claiming exact chunk parity.


### 26.3 cave carver mask pipeline (24 December 2026)

- Ported the 26.3 carver output pipeline: `WorldCarver.carveEllipsoid` now
  records positions into a mask without touching blocks, and a separate
  column-ordered `applyCarvingMask` pass applies aquifer substances, post
  processing marks, surface top-material replacement and the 26.3
  `minecraft:uncarvable` rule (bedrock only; `overworld_carver_replaceables`
  no longer exists in 26.3).
- Added 26.3 versions of the cave/canyon entry points while preserving the
  historical 26.1/26.2 immediate-carving path for legacy tests. The 26.3 path
  threads `start_vertical_radius_multiplier` through tunnel creation
  (default 1.0 for overworld caves) and uses the 26.3 mask bit layout/visit
  ordering (column `z + (x << 4)`, descending contiguous y runs).
- Added an ignored full-chunk diagnostic in
  `crates/bcore-protocol/tests/chunk_26_3_native.rs` that compares generated
  26.3 FULL chunks against the 9 captured native chunks by native block state.
- Measurement on InstaBox `bcore-tests`: FULL state mismatches dropped from
  **33,738/884,736** to **30,573/884,736** after the 26.3 carver pipeline.
  The diagnostic also showed that the remaining dominant pair
  (`air` vs native `deepslate`, 14,869 cells) is already present at the NOISE
  stage (`ChunkStatus::Noise` generates air at e.g. `(-8,-51,0)` while the
  native chunk is deepslate); it is a 26.3 `final_density`/interpolation
  noise-terrain mismatch rather than a carver-mask mismatch. Further work must
  reconcile the 26.3 noise-cave density evaluation before the remaining
  feature/sculk/leaf-litter deltas can be closed to exact chunk parity.


### Correction: 26.3 noise diagnosis, `generate-structures=false`, and capture parity (24 December 2026)

- The earlier `air` vs `deepslate` mismatch at `(-8,-51,0)` was not a
  `final_density` mismatch: direct and chunk-cached 26.3 `final_density` both
  evaluate to native `+0.017683275` at that point (new regression test in
  `density::chunk::tests`). The air came from the **ancient city beardifier**
  being active in BCore while `scripts/migration-26.3/capture_bootstrap.py`
  captured the native 26.3 chunks with `generate-structures=false`.
- Fixed two genuine 26.3 context bugs found during the investigation:
  - `density::chunk::Geometry::context` now propagates `graph.v26_3` into the
    chunk `RootDensity`/vein contexts;
  - structure-start biome/height evaluation now propagates `graph.v26_3`.
- Added vanilla `generate-structures` parity support:
  - `WorldGenerator::with_structures(bool)` / `generates_structures()`;
  - `GenerationWorld::new_26_3_without_structures(seed)` skips structure
    starts/references, beardifier sources and structure feature slots while
    keeping normal biome/terrain/carver/feature generation.
- Re-ran the native 26.3 FULL-state diagnostic under the capture's actual
  `generate-structures=false` setting on InstaBox `bcore-tests`:
  **9,423 / 884,736** state mismatches (down from 30,573 / 884,736; baseline
  before the 26.3 carver/context work was 33,738 / 884,736). Remaining pairs
  are now feature-level: sculk/vein placement, oak/birch leaves and leaf
  litter, and coal-ore/stone feature ordering.


### Feature residual root cause: cross-source scheduling history + 26.3 placed features (24 December 2026)

- Investigation of the remaining 9,423 FULL-state mismatches proved that the
  26.3 tree, decorator and RNG implementations themselves are exact:
  - a native 26.3 probe (`FeatureCatalogReference` + `TreeFeature.place`)
    produced identical RNG draws/next-state to BCore's Rust tree
    implementation for `oak`, `oak_bees_0002_leaf_litter`,
    `birch_bees_0002_leaf_litter` and `fancy_oak_bees_0002_leaf_litter`
    (e.g. `oak` seed 0 next state `-4228798400909351319`, seed 17
    `-5612153055124658280`);
  - replaying the native `trees_birch_and_oak_leaf_litter` selector/tree feature
    over BCore's pre-tree `FeatureRegion` snapshot for chunk `(-1,0)` gave the
    same RNG draw counts per tree (785 and 779) and the same leaf-litter write
    sets as BCore.
- The residual mismatch is caused by **which neighbouring source chunks had
  already executed FEATURES** when a given source ran. Example: BCore's x/z
  layer order had source `(-1,-1)` write leaf litter at `(-4,127,1)` before
  source `(-1,0)` ran, so the 26.3 `surface_water_depth_filter` (max depth 0)
  rejected `(-4,1)`; the native capture has a tree there. This confirms the
  `docs/feature-scheduling.md` warning that native multi-task source execution
  order is required evidence: full-chunk parity against the live-server capture
  must compare under the same source-execution trace, not only a single fresh
  request order.
- Staged the complete native 26.3 `placed_feature` catalog:
  `feature_overrides_26_3.json` now normalises and overrides all 262 existing
  placed features (plus the 10 already-staged dappled-forest features), so
  26.3 mode uses native `offset` (3-coordinate) placement and the 26.3
  placements added to crimson/warped vegetation, seagrass, desert well,
  basalt pillar, etc. while 26.2 keeps its base catalog.
- Added `minecraft:volume_match` predicate support (`min`/`max` inclusive
  volume plus nested `match` predicate) needed by the 26.3 `desert_well`
  placed feature.
- Validation on InstaBox `bcore-tests` after the staged placed-feature catalog:
  - `cargo test -p bcore-worldgen --release --locked -j 2 -- --test-threads=2`
    -> `EXIT=0`;
  - `chunk_26_3_native` staged override/parser tests passed;
  - full-state diagnostic remains 9,423/884,736 under BCore's default fresh
    single-request source order; lowering it to zero requires matching the
    captured native source-execution order (or comparing isolated source
    histories).


### 26.3 native FEATURES trace + zero full-chunk state mismatches (24 December 2026)

- Captured a fresh native 26.3 first-batch world with a bytecode hook at
  `ChunkGenerator.applyBiomeDecoration` logging the exact native FEATURES source
  order. The hook was a temporary instrumented copy of the pinned server JAR and
  is not part of runtime assets. The capture used the pinned seed
  `846692123413862008`, `generate-structures=false`, protocol 777 and forced
  spawn chunk `(-1,0)` (`setworldspawn -8 128 8`); the 9 captured chunk positions
  are the same 3x3 neighbourhood as before.
- Stored the versioned native evidence:
  - `crates/bcore-protocol/data/play_packets_26_3.bin` ? fresh native capture
    (`sha256 18d1301c4d651dcba26b27402d985ccb681c8177a006b05d5c737829f20af577`);
  - `crates/bcore-protocol/data/feature_sources_26_3.json` ? the 25 source
    chunks (relative native execution order) whose FEATURES writes affect the
    9 captured chunks, pinned to the capture hash and JAR hash.
- Ported the 26.3 `SculkSpreader$ChargeCursor` worldgen movement changes:
  - `canMoveToPos` now rejects candidate moves beyond **144 horizontal
    squared blocks** from the patch origin during worldgen;
  - when no valid movement candidate exists the cursor is discharged and its
    charge is zeroed immediately;
  - legacy 26.1/26.2 15-block distance handling remains gated to non-26.3 mode.
- After replaying the native source trace, the staged BCore generator matches
  the captured native 26.3 chunks with **zero block-state mismatches**:
  - `native_26_3_captured_chunk_states_match_staged_worldgen` now runs as a
    non-ignored test and asserts `0 / 884,736` mismatches across all 9 chunks;
  - `cargo test -p bcore-protocol --release --locked -j 1 --test chunk_26_3_native`
    -> **5 passed, 0 failed**;
  - full `bcore-worldgen` release suite -> **EXIT=0**.
- This establishes full-state 26.3 chunk parity for the captured neighbourhood
  under the native feature-source history; other items in the ?? (item/entity
  codec parity, Android/FFI/JNI, survival/entities/physics/containers, Blender
  logo) remain separate workstreams.


### 26.3 item component patch and entity metadata codec parity (24 December 2026)

- Added `crates/bcore-protocol/src/item_components.rs` with stream-exact
  26.2 <-> 26.3 translation for item stacks, `ItemStackTemplate` nested values
  and `DataComponentPatch` added/removed component lists. Component type IDs
  are remapped by authenticated registry key (69 existing types moved; 2 removed
  and 13 new types are rejected fail-closed when they cross versions). Supported
  payload transcoders cover unit/bool/varint/float/string/NBT scalars, lore,
  written books, enchantments, block predicates (`can_place_on`/`can_break`
  including block HolderSet IDs), tools, containers/bundles/charged projectiles
  (nested item stacks/templates), fireworks, lodestone trackers, profiles,
  `tooltip_display` component lists, `entity_data`/`block_entity_data`,
  `debug_stick_state`, trim/instrument/jukebox holders and related components.
  Complex payloads that are not yet transcoded fail closed instead of emitting
  corrupt bytes.
- Added entity metadata payload translation in the same module: existing
  serializer IDs 0..36 are preserved, `ITEM_STACK` values recursively remap
  their item IDs/component patch, `BLOCK_STATE`/`OPTIONAL_BLOCK_STATE` values
  remap block-state IDs through the authenticated state table, and optional
  fields are skipped/remapped with exact boundaries. Outbound translation now
  covers `set_player_inventory`, `set_equipment`, `set_entity_data`,
  `container_set_slot`, `container_set_content` and `set_cursor_item`; inbound
  creative-slot stacks use the reverse path.
- Added versioned native evidence
  `crates/bcore-protocol/data/item_entity_codecs_26_3.json` captured from fresh
  26.2 (`sha256 183c...23e8`) and 26.3 (`sha256 a362...8ae6`) servers: 19
  clientbound `container_set_slot` component samples (dyed_color, dye, map_id,
  note_block_sound, can_place_on/can_break, writable/written book, container,
  charged_projectiles, bundle_contents, enchantments, instrument,
  firework_explosion, fireworks, lodestone_tracker, tool, profile,
  custom_name+lore) and 7 `set_entity_data` samples (cow/sheep/armadillo data
  and item-entity stacks with custom_name/damage/max_stack_size/unbreakable).
  The new unit test translates every 26.2 payload to the expected 26.3 payload
  byte-for-byte and reverses every item stack through the 26.3 -> 26.2
  inline cursor codec; a second test covers shifted block IDs inside
  `can_place_on` holder sets and block-state metadata.
- Updated stale assertions in the shared wire test to the current native 26.3
  capture (time payload values/clock order and spawn position), discovered
  because the new capture fixture replaced the old one.
- Checks on InstaBox `bcore-tests`:
  - `cargo test -p bcore-protocol --release --locked -j 2` -> **EXIT=0**
    (all protocol lib, unit, integration and doc tests passed; no failures);
  - full `cargo test --workspace --release --locked -j 2` -> **EXIT=0**
    (all workspace crates and integration suites passed with the new codec
    fixture and tests).


### Complete 26.2 item-component payload coverage and sound-event mapping (24 December 2026)

- Extended `crates/bcore-protocol/src/item_components.rs` so every data component
  type present in the 26.2 registry has a stream-exact payload decoder/encoder in
  the 26.2 -> 26.3 direction; 26.3-only component types still fail closed when
  translated back to 26.2.
- Newly supported payloads include slash-named variant/color components
  (`cow/variant`, `wolf/collar`, `sheep/color`, ...), `damage_type`,
  `use_effects`, `food`, `use_cooldown`, `weapon`, `attack_range`,
  `attribute_modifiers`, `equippable`, `blocks_attacks`, `piercing_weapon`,
  `kinetic_weapon`, `swing_animation`/animation components, `potion_contents`
  (including recursive `MobEffectInstance` details), `banner_patterns`,
  `pot_decorations` (direction-specific 26.2 item list <-> 26.3 optional
  templates), `bees`, `break_sound`, `consumable`, `death_protection`
  (`ConsumeEffect` types), and NBT-backed `map_decorations` / `recipes` /
  `container_loot`.
- Added the pinned native sound-event map
  `crates/bcore-protocol/data/sound_events_26_3.json` (1,968 -> 1,991 events,
  23 added, 1,476 renumbered) captured from the verified 26.2/26.3 JARs.
  `SoundEvent.STREAM_CODEC` holders in components and consume effects remap
  through it (verified by `equippable`, `break_sound`, and `consumable`).
- Extended the native fixture
  `crates/bcore-protocol/data/item_entity_codecs_26_3.json` from 19 to **38**
  `container_set_slot` component samples (adding attribute modifiers, damage
  type, use effects, food, cooldown, weapon, attack range, map decorations,
  recipes, potion contents, banner patterns, bees, equippable, blocks attacks,
  piercing weapon, break sound, consumable, death protection and pot
  decorations). Every sample is asserted byte-for-byte in both directions
  (26.2 -> 26.3 outbound and 26.3 -> 26.2 inline cursor reverse). Entity
  metadata translation also now handles optional living-entity references
  (UUID) and optional global positions (dimension key + BlockPos); non-empty
  particle serializers remain fail-closed.
- Checks on InstaBox `bcore-tests`:
  - `cargo test -p bcore-protocol --release --locked -j 1 --lib protocol_26_3::tests`
    -> **10 passed / 0 failed**;
  - `cargo test --workspace --release --locked -j 2` -> **EXIT=0**.


### Read-only Rust/FFI status boundary and Android cross-compile smoke (24 December 2026)

- Extracted the read-only JSON contract into
  `crates/bcore-protocol/src/control.rs` (shared by the HTTP control API and
  FFI) and added `World::in_memory_version` / `new_shared_server_26_3` so an
  isolated `SharedServer` can report the 26.3 identity without touching disk.
- Added workspace crate `bcore-ffi` (`cdylib` + `staticlib` + `rlib`) with:
  - safe Rust `StatusServer` API matching HTTP `/health`, `/metrics`, `/players`;
  - integer-handle C ABI in `crates/bcore-ffi/include/bcore_ffi.h` (create /
    destroy / cached JSON responses / protocol/data/player-count/view-distance
    getters), with no raw-pointer inputs and no write operations.
- Verified on InstaBox `bcore-tests`:
  - `cargo test -p bcore-ffi --release --locked -j 1` -> **2 passed / 0 failed**;
  - `cargo +nightly-2026-08-21 check -p bcore-ffi --target x86_64-linux-android
    --release --locked -j 2` -> **EXIT=0**;
  - host Linux C smoke linked against `libbcore_ffi.so` returned the exact
    26.3 health/metrics/players JSON and `protocol=777 data=5023`;
  - local NDK 30.0.14904198 `cargo +nightly-2026-08-21 build -p bcore-ffi
    --target x86_64-linux-android --release --locked -j 2` -> **EXIT=0**,
    producing ELF x86_64 `libbcore_ffi.so` (9,450,968 bytes) and
    `libbcore_ffi.a`; `llvm-nm -D` shows all 14 `bcore_ffi_*` exports.
- Scope boundary: verified Rust/FFI boundary and Android cross-compile smoke;
  APK/UI packaging and JNI bridge are not yet implemented.


### Android JNI wrapper, Gradle project and debug APK (31 December 2026)

- Added `crates/bcore-jni` (`cdylib`) with 13 `Java_dev_bcore_app_NativeStatus_*`
  exports over `bcore-ffi`; no gameplay/write path crosses JNI.
- Added `android/` Gradle project (AGP 8.13.2, compileSdk 36, minSdk 28, Java
  17, plain `Activity` UI, no AndroidX/Compose dependencies),
  `scripts/build-android-jni.py` (NDK linker selection + cargo build + ABI
  staging), `android/README.md` and `android/.gitignore` (generated `.so`,
  Gradle/APK outputs not committed).
- Verified on local Android SDK 36 / NDK 30.0.14904198:
  - native builds for `x86_64-linux-android` and `aarch64-linux-android`
    succeeded (ELF x86_64 9,492,192 B; ELF arm64-v8a 9,572,712 B) with all 13
    JNI symbols exported;
  - `gradle -p android assembleDebug --offline --no-daemon` succeeded and
    produced `app-debug.apk` (19,096,424 bytes, v2-signed with debug key);
  - `aapt2 dump badging` confirmed package `dev.bcore.app`, launchable
    `MainActivity`, minSdk 28 / targetSdk 36 and native-code
    `arm64-v8a`, `x86_64`;
  - APK contains both `libbcore_jni.so` ABIs, manifest and dex classes;
    `dexdump` found `MainActivity` and `NativeStatus`.
- Linux host JVM `-Xcheck:jni` verified all 13 methods. The test exposed a
  mismatch between FFI defaults (32 and 8 chunks); both now return 8.
- The x86_64 Android 13 emulator displayed the expected three JSON responses
  at cold start and after Refresh. ARM64 hardware execution, release signing
  and store packaging remain open. The app reads an isolated snapshot.

### 26.3 container content translation (31 December 2026)

`container_set_content` now writes the previously validated count instead of
reading the first stack as another count. All **11** `protocol_26_3` unit tests
passed on `bcore-tests`, including empty, 46-slot and multibyte counts, an
invalid length and 38 captured stack variants reconstructed in both a slot and
the carried stack. These constructed packets test the codec independently of
inventory gameplay.

### Client configuration, particles and live light updates (31 December 2026)

- `38abedc`: **1,006 passed, 0 failed, 4 ignored** in 78 suites on
  `bcore-tests`. [CI](https://github.com/HVHBIGNAME/BCore/actions/runs/52856272672)
  and [Pages](https://github.com/HVHBIGNAME/BCore/actions/runs/52856272800) passed.
- [GameplayReference](../scripts/migration-26.3/GameplayReference.java) and
  [its runner](../scripts/migration-26.3/run_gameplay_reference.py) ran twice
  per pinned release. Both runs matched for 160 protocol 776 and 163 protocol
  777 payloads, including native encode, decode and re-encode. The generated
  tables also record 248 shared dry mining rules based on block queries and
  loot-table projections. Live mining needs a separate test.
- 125 shared particle types (82 renumbered) now translate in entity metadata,
  including lists, item templates, block states and both vibration sources.
  The three poplar leaf types have no legacy equivalent. The `level_particles`
  packet moves the particle to the front in 777 and uses three speed components,
  a VarInt count and a randomization mode. The probe covers flame, block and item.
- Corrected `light_update` BitSet encoding and previous game mode in login and
  respawn. Block corrections now support the extended worldgen state range.
  The bootstrap manifest separately identifies the captured login/configuration
  and the instrumented FEATURES play capture; a regression test checks all three
  file sizes and hashes.
- 26.3 accepts the client settings and brand during configuration. It sends
  the held slot, load-start event and initial inventory before the first chunk
  batch. `bcore-protocol --lib --test protocol_26_3_server_join` passed **229/229**
  on `bcore-tests`. The live TCP test uses a protocol client; GUI validation
  remains separate.

### Player inventory and survival placement (31 December 2026)

The tick now owns the 46-slot player menu, cursor and state ID. The 27 main
slots, nine hotbar slots and offhand accept the 253 supported unpatched block
items. Pickup, split, merge, shift-click, hotbar/offhand swaps, creative clone,
drag distribution, double-click collection and close are handled on the server.
Crafting and armour slots are reserved. A stale state ID receives the current
menu. Client predictions are decoded as `HashedStack` and never supply inventory
contents. Survival consumes one item only after a successful block change.

`bcore-tests`: **249 passed, 0 failed** across the library and three TCP suites
(`protocol_26_3_server_join`, `block_actions`, `pillar_actions`). A live 777
session sent a split prediction of 64+64 for a stack of seven. It received 3+4,
then the same correction on stale replay. Closing the menu returned the cursor
items. A 776 session verified both hands, occupied positions and empty stacks.

### Java client 26.3

Проверка на `bcore-tests` (Linux x86_64, Java 25, Xvfb, Vulkan 1.4.305,
Mesa llvmpipe). Размеры и SHA-1 официального клиента и 66 библиотек сверены
с метаданными релиза 26.3. Версия внутри JAR: protocol 777, data 5023.
Использованы изолированный профиль и локальный офлайн-сервер BCore с
`--view-distance 2 --seed 846692123413862008` на `127.0.0.1`.

1. В первой успешной сессии клиент отрисовал лес и интерфейс выживания.
   Проверены `/version` (26.3, 777), `/list`, открытие инвентаря и движение.
   После остановки в отдельном мире было 25 файлов BCC.
2. Первая попытка добычи в пещере не дала подтверждённого изменения.
   Для повторной проверки выбран освещённый склон на копии этих 25 чанков.
   После `/tp 29.5 119 -15.5` при нулевых углах камеры левая кнопка мыши
   разрушила травяной блок. В инвентаре появился один блок земли в первом
   слоте. Правая кнопка вернула землю на место, слот опустел. Независимое
   чтение палитры BCC в `(29, 120, -15)` дало **9 → 0 → 10**. Сервер
   завершился командой `stop` с кодом 0. Во всех десяти отчётах было 20 TPS.

[Версии и хэши проверок](metrics/java-client-26_3-survival.json). На машине
не работал OpenGL через GLX, клиент перешёл на программный Vulkan. Не проверялись
онлайн-авторизация, Realms, диктор, звуки, производительность GPU и полёт с
радиусом 32. Клиент, его библиотеки, миры и локальные снимки экрана не входят в Git.

### Добыча, предметы и статические столкновения

Два запуска [Java-пробы](../scripts/migration-26.3/CollisionReference.java)
на каждую версию дали одинаковые результаты. [Сборщик](../scripts/migration-26.3/run_collision_reference.py)
сохранил 330 форм, включая пустую; для 298 динамических или смещаемых
состояний каждой версии формы исключены. Проверено по 72 осевых перемещения
для 26.2 и 26.3. Предметы используют эту геометрию только в загруженных чанках.

248 правил добычи охватывают 363 состояния. Для 93 видов блоков определён
однозначный дроп без инструмента, для 155 нужен инструмент, чтобы получить
дроп. Сервер проверяет режим, руку, дальность, начальное состояние, готовность
после телепорта и время добычи. Быстрая смена режима туда и обратно прерывает
добычу. Полученный предмет можно выбросить из меню или активной руки. Задержка
подбора составляет 10 тиков для добычи, 40 для выбрасывания; срок жизни —
6000 обработанных тиков. Лимит 1024 предмета на мир проверяется до изъятия.

TCP-тесты проверили повторный STOP, ABORT, смену слота и режима, позднего
наблюдателя, выход из зоны видимости, отказ удалённой цели, оба протокола
и содержимое повторно отправленного чанка после перезапуска. Упрощённые
траектории, динамические формы, инструменты, чары, случайный дроп, слияние
предметов и долговременное сохранение игровых сущностей требуют доработки.
Анимация подбора видна получателю, удаление предмета — всем его наблюдателям.

`cargo +nightly-2026-08-21 test --release --locked -j 2 --workspace --no-fail-fast -- --test-threads=2`:
**1028 passed, 0 failed, 4 ignored, 78 suites**. Сверены 552 файла workspace
с нормализацией текстовых окончаний строк. Пропуски: JVM с плагином, два
бенчмарка и внешняя выборка мира. Отдельно прошли 116 и 7 Python-тестов
миграции и проверка семи SVG.

### Состояние игрока и повторная проверка клиента — 31 декабря 2026

[Код `c18f792`](https://github.com/HVHBIGNAME/BCore/commit/c18f792f5d5733be1a4d11222e0f07d67beb2655) ·
[Снимки состояния и хэши](metrics/java-client-26_3-player.json) ·
[Java-проба](../scripts/migration-26.3/SurvivalReference.java).

Движение, подтверждения, команды и изменения инвентаря обрабатываются по порядку
на игровом тике. Сервер проверяет пересечения со статическими формами, определяет
опору, считает высоту падения и расход сил. После шести тиков без вертикального
движения над пустотой сервер продолжает падение. Локальная поправка позиции
сохраняет загруженные чанки. Телепорт и возрождение сбрасывают старую подписку.
После Respawn нужны подтверждение нового ID и `player_loaded`.

В 26.3 код 1 в `player_action` означает смену грани. В первой проверке клиента
отпускание правой кнопки переносило оставшийся хлеб во вторую руку. Проба двух
версий подтвердила сдвиг семи действий после `START_DESTROY_BLOCK`. Теперь
декодер учитывает версию до передачи действия на тик. Данные подтверждения
телепорта 777 проходят проверку движения. Для метаданных воздуха разрешены
отрицательные значения VarInt, для идентификаторов сохраняется проверка диапазона.

Проверка в двух отдельных копиях мира, условия как в [первой сессии](#java-client-263):

1. Падение с `(2.5, 136, 9.5)` на Y=127. После начала регенерации — 15,5 HP.
   Из консоли выданы два хлеба, 8 уровней и 6 очков, применён `hunger 2 255`.
   Правая кнопка запустила анимацию еды. Показатель еды вырос с 10 до 15,
   насыщение с 0 до 6, в слоте 0 остался один хлеб. После падения с Y=160
   сервер показал 0 HP и пустой инвентарь. После нажатия Respawn — 20 HP,
   еда 20, насыщение 5, уровень и общий опыт 0. Клавиша W изменила Z с 0 до 0,70.
2. После выдачи прав оператора и `/tp 29.5 119 -15.5` повторены добыча, подбор
   и установка. Три чтения BCC дали те же `9 → 0 → 10` и те же хэши, что раньше.
   В обеих сессиях сервер остановлен через `stop`, код 0. Все 20 окон показали
   20 TPS, максимальное время игровой работы за тик — 3,35 мс. Это малый мир
   и один офлайн-игрок с радиусом 2.

Для оператора доступны `/give`, `/clear`, `/kill`, `/xp` и `/experience`,
`/effect`, `/difficulty`, `/gamemode`, `/tp`, `/data get entity <игрок> [поле]`.
В чате можно указать имя или `@s`; в консоли требуется имя. `/spawn` для себя
доступен обычному игроку. Снимок `/data` — JSON выбранных полей. При нехватке
места `/give` отклоняется целиком. При достижении 1024 выпавших предметов
оставшиеся стеки сохраняются у игрока при возрождении. Сложность по умолчанию
Easy. Долговременной записи игрока и сложности на этом этапе ещё нет.

По два JVM-процесса на версию дали одинаковые данные внутри каждой версии:
60 пакетов 776 и 61 пакет 777, 40 и 56 приземлений, 45 расчётов падения,
161 снимок голода, 60 изменений опыта и 56 случаев семи активных эффектов.
Для сопротивления и медленного падения есть отдельные тесты. На `bcore-tests`
прошли 303 проверки в пяти наборах, затем **1059 / 0 / 4** в 78 наборах workspace.
Совпали 563 исходных файла с нормализацией окончаний строк. Пропуски те же,
что в проверке добычи. Полные позы, боевые атрибуты, броня, крафт и зелья открыты.

### Дыхание, огонь и замерзание — 31 декабря 2026

[Код `0e9e3d6`](https://github.com/HVHBIGNAME/BCore/commit/0e9e3d609e0fa86744fb070b82e5dd196442c218) ·
[Две сессии клиента и хэши](metrics/java-client-26_3-environment.json) ·
[Java-проба](../scripts/migration-26.3/EnvironmentReference.java) ·
[Воспроизведение](../scripts/migration-26.3/README.md).

Тик читает уже доставленные игроку чанки. Для урона и тушения он учитывает
пройденный путь, для дыхания — конечную высоту глаз. Порядок осей сохраняется
и при столкновении, которое сокращает одну из составляющих движения. Несколько
пакетов за тик не ускоряют расход воздуха. При неполной доставке проверка
откладывается без запроса генерации. `/data get entity` показывает `Air`, `Fire`
и `TicksFrozen`. Добавлены три эффекта: `fire_resistance`, `water_breathing`
и `breath_of_the_nautilus`.

Два запуска JVM каждой версии дали одинаковые результаты внутри версии:

- Проверены тип, количество и признак источника жидкости, прочность нижней
  грани для 32 366 и 35 723 состояний. `isSuffocating` вернул true для 2 948
  и 3 027 состояний. Для урона требуется пересечение со статической формой у глаз.
- Из 192 пар высот в четырёх случаях 777 заполняет зазор над источником под
  прочной нижней гранью для проверки глаз. Физическая высота жидкости не меняется.
- В 96 случаях `StepBasedCollector` получал два контакта за один или два шага.
  Вода и лава в одном шаге тушат игрока. Вода перед лавой в разных шагах
  оставляет 300 тиков горения. Первоначальное объединение контактов за весь тик
  теряло это различие. Исправление учитывает порядок пересечения ячеек.
- Проба регистрирует запросы урона до защиты и интервала неуязвимости;
  изменение рыхлого снега запрещено в тестовом мире. Проверены десять видов
  урона, 20 сочетаний возраста куста и скорости, по 14 пакетов на версию,
  таймеры и отдельный источник случайных чисел для огня.

Семь TCP-сценариев для каждой версии проверили цепочку `299 … −19 → 0`,
утопление и восстановление по 4 за тик в пузырьковой колонне, флаги игрока,
магму, оттаивание, кусты, удушье, движение около стены и через обе жидкости,
смерть от лавы с неполным воздухом и его сброс при возрождении.
Прошли **320** проверок в пяти наборах, затем **1076 / 0 / 4** в 78 наборах
workspace. Сверены 569 файлов с нормализацией окончаний строк, 22 изменённых
файла совпали с Git побайтно. Пропущены тест JVM-плагина, два бенчмарка и
сравнение с внешней выборкой мира. Прошёл 231 Python-тест и сверены семь SVG.

В клиенте 26.3 повторены одинаковые действия на отдельных копиях мира.
Второй запуск (`probe10`) использует сборку после исправления порядка контактов.
Проверены источники лавы `(12,64,3)` и воды `(46,93,−7)` вместе с блоками над ними
чтением BCC. При защите в лаве оставалось 20 HP, после её снятия — 16.
На суше зарегистрированы 10 HP и `Fire=272`. В воде огонь погас, `Air=214`.
Breath of the Nautilus удержал запас на 205 между двумя замерами. Water Breathing
восстановил 300. После снятия обоих эффектов воздух упал до 50 и затем до −9
уже после первого урона при утоплении. На суше — 8 HP и 300 воздуха. Снимки
делались асинхронно; в первом запуске значения в воде отличались на один тик.

В `probe10` все 14 окон (1411 тиков) показали 20 TPS, максимум игровой работы
за тик 3,30 мс. В `probe9` — 14 окон, 1413 тиков и 2,52 мс. Оба сервера
остановлены штатно с кодом 0. Это один локальный игрок, радиус 2, программный
Vulkan. Течения, разлив, позы плавания, динамические формы, броня и изменения
самого мира от огня или снега остаются за пределами проверки.

### Одиночные сундуки и перенос предметов — 31 декабря 2026

[Код `db17ff0`](https://github.com/HVHBIGNAME/BCore/commit/db17ff056b21c565b8a1f142ed2cec51387efc94) ·
[Снимки, хэши и условия](metrics/java-client-26_3-chest.json) ·
[Проверка меню](../scripts/migration-26.3/ChestReference.java) ·
[Проверка добычи](../scripts/migration-26.3/ChestLootReference.java) ·
[Команды воспроизведения](../scripts/migration-26.3/README.md).

Для обычного сундука сервер проверяет доставку чанка, расстояние от глаз до
блока и препятствие над крышкой. В выживании для открытия нужно расстояние
меньше 5,5 блока, для сохранения окна — меньше 8,5. В творческом режиме
пределы равны 6 и 9. Наблюдатель может читать уже заполненный сундук.
Shift с предметом в руке позволяет пропустить открытие. При смене режима,
телепорте, смерти и потере доступа окно закрывается. Открытие и закрытие
первым и последним игроком сопровождаются звуком. Для счётчика зрителей
используется `block_event` с ID блока 201 в 776 и 245 в 777.

Содержимым сундука владеет загруженный чанк. Тик применяет клик к копии
инвентаря, сверяет исходные слоты с текущими и только после успешной замены
обновляет игрока и остальных зрителей. Чтение заполненного сундука сохраняет
байты чанка. При частичном заполнении инвентаря сначала возвращается доступная
часть стека с курсора. Явное закрытие выбрасывает остаток, если возможен дроп.
Перенос во вторую руку, подбор и команды обновляют её отдельно от 63 слотов окна.

Два запуска JVM на каждую версию и пробу совпали. Проверены 19 кликов, разметка
слотов, 105 номеров окон, 144 положения игрока, препятствия для 32 366 и 35 723
состояний, по десять пакетов меню и семь пакетов с компонентами. `/give` учитывает
лимиты общих предметов. `/data get entity` показывает сохранённые компоненты.

Из 56 таблиц 26.2 и 58 таблиц 26.3 проверены 53 общие. На 166 вариантах
заполнения при удаче +0.0 совпали результаты с игроком и без него. Rust
воспроизвёл 4482 слота, включая 1464 занятых, и прочитал их после записи NBT.
Проверены два биома для шахты. Три таблицы с картами, две таблицы лагерей
и ключи с нулевым сидом остаются отложенными.

Пять сценариев TCP на каждой версии проверили двух одновременных зрителей,
устаревшие клики, полный инвентарь, ограничения наблюдателя, закрытие окна,
перезапуск мира и смерть с предметом на курсоре. Во втором клиенте тест идёт
к месту приземления предмета из пакета `teleport_entity`, подбирает его и
выбрасывает через меню. Оба зачарования сохранились. Прошли 332 теста в пяти
наборах, затем **1092 / 0 / 4** в 79 наборах workspace. Побайтно сверены с Git
577 файлов workspace и 30 файлов Java и Python из `scripts/migration-26.3`.
Пропуски прежние: JVM-плагин, два бенчмарка и сравнение с внешней выборкой мира.

Две отдельные копии мира по 25 чанков, один официальный клиент 26.3 и радиус 2.
В консоли выполнена команда `tp BCoreProbe 9.5 -47 8.5 0 30`. Игрок открыл
сундук `(9, −47, 10)` с 12 стеками. Железные поножи перемещены из слота 3
через слот 8 панели в слот 26 сундука. Десять факелов душ прошли путь `2 → 8 → 0`.
При повторном открытии видны Protection III и Unbreaking III. В обеих сессиях
побайтно совпали шесть снимков игрока и шесть чтений сохранённого сундука.
Изменился только `c.0.0.bcc`. В `probe11` зарегистрировано 1105 тиков, максимум
2,49 мс игровой работы за тик. В `probe12` после исправлений второй руки и
закрытия — 1108 тиков и 4,50 мс. Все 22 окна показали 20 TPS. Оба сервера
остановились с кодом 0. Звук на клиенте был выключен, пакеты сверялись отдельно.

На этой ревизии личный инвентарь при выходе ещё не записывается. Двойные сундуки,
ловушки, замки, имена, проверка сидящих кошек, установка и разрушение сундуков,
применение чар в бою и перенос всех компонентов требуют отдельных проверок.

<a id="player-data"></a>
### Сохранение профиля и восстановление после перезапуска — 31 декабря 2026

[Код `80bc098`](https://github.com/HVHBIGNAME/BCore/commit/80bc09800c9ad45355efde65ff50b0b6361cc637) ·
[Условия и хэши](metrics/java-client-26_3-profile.json) ·
[Java-проба](../scripts/migration-26.3/PlayerDataReference.java) ·
[Эталон](../crates/bcore-protocol/data/player_data_26_3.json) ·
[Сетевые сценарии](../crates/bcore-protocol/tests/block_actions/profile.rs)

В каждом принятом мире сервер записывает `players/data/<UUID>.dat`. Ключом служит
офлайн-UUID v3 из строки `OfflinePlayer:<имя>` в UTF-8 с учётом регистра.
UUID из запроса клиента по-прежнему возвращается в ответе на вход. С момента
начала входа до снятия последнего снимка профилем владеет одно соединение.
При обрыве на этапе конфигурации сервер освобождает имя. В офлайн-режиме
нет подтверждения личности: доступ к серверу следует ограничить доверенной сетью.

Файл содержит сжатый gzip корневой Compound с пустым именем. Сервер проверяет
версию данных, UUID, измерение, сид, отпечаток реестра, типы и диапазоны полей.
Повреждённые файлы, повторы ключей или слотов, неизвестные компоненты и лишние поля
блокируют вход этого игрока. При ошибке чтения оригинал остаётся на месте.
Расширение `bcore` хранит версию схемы, данные мира, возраст в тиках, последний
урон, накопленный подъём и при необходимости остаток на курсоре и длинный таймер
горения. В 776 там же хранится время неуязвимости, в 777 это поле `invulnerable_time`
в корне. Импорт произвольных файлов Java и перенос между версиями пока не реализованы.

Обе версии восстанавливают позицию и направление взгляда, режим, опору,
вертикальную скорость и высоту падения, здоровье, питание, опыт, воздух, горение,
замерзание и поддерживаемые эффекты со скрытыми продолжениями. В `Inventory`
попадают слоты 0–35, в `equipment.offhand` — вторая рука. Предмет с курсора
переходит в доступные слоты по правилам закрытия. Если они заполнены, остаток
возвращается на курсор при входе. Временные окна и незавершённые действия
сбрасываются. `/spawn` и возрождение используют точку на поверхности мира.

Тик снимает копии при изменении личных слотов, выходе, каждые 6000 тиков и
при остановке. В рабочем режиме кодирование, сжатие и запись выполняет тот же
поток, который сохраняет чанки. Пока он занят, быстрый повторный вход получает
последний снимок из памяти. Успех старой записи не снимает новую с очереди.
После подготовки и синхронизации временных файлов игроков записываются чанки,
затем каждый `.dat` заменяется переименованием. Подтверждения изменений блоков
дожидаются завершения записи. В этой ревизии отдельные файлы заменяются атомарно,
а общего журнала восстановления при аварии между заменами ещё нет. Перед созданием
резервной копии остановите сервер и сохраните каталог мира целиком. Упавшие
предметы на земле по-прежнему живут только в памяти.

Два запуска JVM на каждую версию дали одинаковые результаты для шести имён,
четырёх режимов, пустого и заполненного инвентаря, повреждённой кирки, яиц,
питания и скрытого эффекта. Пять сетевых сценариев выполнены и на 776, и на 777.
Проверены ошибки входа, одновременный вход, смена UUID клиента, быстрый повторный
вход, смерть, возрождение, полный инвентарь, открытое меню при остановке и
восстановление под землёй. Первый расширенный прогон отклонил пакет опыта `0x69`.
Теперь тест сверяет его с пакетом 26 из записи входа Java 26.3 и требует единственную
отправку до первого набора чанков. Повтор: **356 / 0 / 0** в семи наборах.
Полный прогон: **1106 / 0 / 4** в 79 наборах. С Git побайтно совпали 586 файлов
рабочего пространства и 32 файла Java и Python. Четыре пропуска остались прежними.

В `probe13` клиент 26.3 забрал из сундука древнего города десять факелов душ
и взял на курсор железные поножи. Сервер остановили при открытом меню.
В `probe14` запустили новые процессы сервера и клиента на копии сохранённого
мира. Игрок оказался у того же сундука в `(9.5, −47, 8.5)` с углами `(0°, 30°)`,
уровнем 8, шестью очками опыта, бессрочной огнестойкостью и 13 яйцами во второй
руке. Факелы остались в выбранном слоте 8, поножи заняли слот 0. На экране видны
Protection III и Unbreaking III. В сундуке после перезапуска было 10 стеков,
после возврата поножей — 11. В обоих случаях отдельно прочитаны gzip NBT профиля
и содержимое BCC. Оба сервера завершились с кодом 0, все 17 окон показали 20 TPS
при одном клиенте и радиусе 2. Максимум игровой работы за тик: 2,71 и 5,89 мс.

<a id="double-chests"></a>
### Двойные сундуки и сундуки-ловушки — 1 января 2027

[Данные мира `493bf63`](https://github.com/HVHBIGNAME/BCore/commit/493bf639929b164b62f64e7443442c459dcd9e66) ·
[Меню и сеть `d4a39a7`](https://github.com/HVHBIGNAME/BCore/commit/d4a39a7f1ada57ca75df35d3240c4093ed8abf4c) ·
[Java-проба](../scripts/migration-26.3/DoubleChestReference.java) ·
[Эталон](../crates/bcore-worldgen/tests/data/double_chest_26_3.json) ·
[Условия и хэши](metrics/java-client-26_3-double-chest.json)

Меню `generic_9x6` открывается с любой половины. Слоты 0–26 принадлежат
блоку `right`, 27–53 — `left`, 54–80 — основному инвентарю игрока, 81–89 —
панели быстрого доступа. Курсор и вторая рука передаются отдельно. Для пары
должны совпадать тип блока и направление, а стороны должны дополнять друг друга.
Вода в одной половине соединению не мешает. Если загруженный сосед не подходит
или у него нет блоковой сущности, доступна одна половина. Отсутствующий чанк
не считается воздухом. Для доступа к паре игроку нужны обе колонки. При открытии
проверяется расстояние до выбранного блока и препятствия над обеими крышками,
при удержании окна — расстояние до каждой половины.

Игровой тик проверяет обе таблицы добычи и исходные предметы до первой выдачи.
У половин собственные сид, координаты и условия биома. Неизвестная таблица,
неподдерживаемая карта, нулевой сид или вход наблюдателя до заполнения оставляют
ключи на месте. При переносе сервер сверяет все 54 исходных слота и подготавливает
NBT изменённых половин до общей записи в память. Если изменились две колонки,
они получают одну ревизию. Завершение старого сохранения не снимает новую
ревизию с очереди. Восстановление при прерывании записи нескольких файлов
проверено [отдельно в следующей ревизии](#save-recovery).

При изменении числа игроков сервер отправляет событие для каждой крышки.
Звук в центре пары слышен один раз при первом открытии и последнем закрытии.
Наблюдатели видят содержимое, не меняют его и не влияют на счётчик. Для ловушки
`ServerState::trapped_chest_signal` выдаёт число открывших её игроков с пределом
15, `trapped_chest_direct_signal` учитывает направление запроса от получателя.
Приём сигнала соседними блоками, распространение по цепям, отложенная проверка
открывших через пять тиков и игровые события вибраций остаются открытыми.

Два запуска JVM на каждую версию совпали. Сравнены 416 результатов соединения
с учётом и без учёта препятствия, 114 положений глаз, 20 последовательных кликов,
39 пакетов на протокол, 18 значений счётчика и шесть направлений прямого сигнала.
Первый прогон Rust выявил отсутствие описания пустой ловушки. Дополнительная
Java-проверка сохранения и загрузки подтвердила, что при одинаковом содержимом
обычный сундук и ловушка имеют разные идентификаторы блоковых сущностей (1 и 2).
После исправления в трёх наборах мира и добычи прошли 442 теста, пропущены два.
Повторные запуски проб одиночных сундуков, добычи, выживания, окружения и
профилей побайтно воспроизвели прежние файлы.

[Пять сетевых сценариев](../crates/bcore-protocol/tests/block_actions/double_chest.rs)
на каждом протоколе проверили общий доступ с противоположных сторон, одновременный
Shift-клик по последнему слоту, перетаскивание через границу чанков, вторую руку,
устаревшее окно, смерть, отключение и восстановление. Семь наборов протокола:
**366 прошли, ошибок и пропусков нет**. Полная проверка `--workspace --release
--locked` на InstaBox: **1120 прошли, 0 ошибок, 4 пропущены** в 79 наборах.
Побайтно совпали 592 файла рабочего пространства и 34 файла Java и Python.
Пропущены два измерения скорости, внешний эталон мира и проверка JVM-плагина.

В официальном клиенте 26.3 проверены две пары в [отдельном плоском мире](../crates/bcore-protocol/examples/chest_fixture.rs)
из 25 чанков. Блоки заданы заранее. В `probe15` игрок забрал 10 факелов душ из
обычного сундука и один предмет гнилой плоти из ловушки. Две пары поножей с
Protection III и Unbreaking III переместились из слотов 3 в слоты 27 и 53.
При открытой ловушке сервер штатно остановили. В `probe16` новые процессы
сервера и клиента открыли копию результата. Игрок вернулся в `(15.5, 65, 4.5)`
с прежними предметами. Поножи из ловушки перешли в слот 6 панели, а поножи
из обычного сундука вернулись из слота 27 в 3 после открытия с другой стороны.
Прочитаны оба профиля gzip NBT и девять снимков содержимого сундуков из BCC.
В каждом запуске изменились только `c.0.0.bcc` и `c.1.0.bcc`. Оба сервера
завершились с кодом 0. Во всех 22 окнах при одном клиенте и радиусе 2 получено
20 TPS, максимум работы за тик — 2,26 и 2,49 мс. Версия 776 проверена по TCP
и на JVM. Установка и разрушение сундуков, замки, имена и сидящие кошки требуют
дальнейшей работы.

<a id="save-recovery"></a>
### Восстановление после прерывания записи — 1 января 2027

[Код `e282e79`](https://github.com/HVHBIGNAME/BCore/commit/e282e794f676c0bfd99d521d2230f5f5479b9d3f) ·
[Проверка на отдельных процессах](../crates/bcore-protocol/src/blocks/profile/tests/recovery.rs) ·
[Проверка ошибок](../crates/bcore-protocol/src/chunk_store/journal/tests.rs) ·
[Результаты и хэши](metrics/gameplay-save-recovery-26_3.json)

Поток сохранения записывает изменённые BCC и профили одного снимка в каталог
`.bcore-save-v1.staging`. Там же лежит манифест с версией мира, сидом, отпечатком
реестра, координатами чанков, UUID игроков и SHA-256 предыдущих и новых данных.
Все пути сервер строит сам. После проверки и синхронизации файлов сервер
переименовывает каталог в `.bcore-save-v1.pending`. Это точка фиксации.
При остановке используется тот же путь записи. BCC v6 и схема профилей сохраняются.

До фиксации действуют прежние файлы. После неё при открытии мира сервер проверяет
весь набор до первого переименования, пропускает уже установленные файлы и
завершает оставшиеся замены. Тик получает подтверждение после записи всего набора.
При несовместимых метаданных, повреждении зафиксированных файлов или конфликте
с посторонней правкой сервер отказывает в открытии. Сохраните копию **всего**
каталога, включая скрытые подкаталоги. Не удаляйте `.pending` вручную и не
открывайте такой мир старой сборкой. Для восстановления из резервной копии
используйте согласованный снимок каталога, сделанный после остановки сервера.

В двух чанках установлены половины одного сундука. До переноса у Builder было
13 единиц хлеба, после него у двух игроков осталось 1 и 2, в половинах — 3 и 7.
Процессы завершали без выполнения деструкторов в восьми точках на каждой версии.
После фиксации отдельно пять раз подряд прерывали само восстановление. Проверены
промежуточные файлы и два повторных открытия каждого мира. Ещё один выход
использовали для проверки конфликта профиля. Всего **27 аварийных выходов**
за прогон. Суммарно сохранились все 13 предметов. Отдельно проверены 13 вариантов
ошибок журнала и мира, символьные ссылки, запрет прямой записи поверх прерванной
транзакции и повторная попытка после исправления данных.

На InstaBox прошли 27 целевых тестов и расширенный набор из 414 тестов.
Workspace release: **1127 прошли, 0 ошибок, 4 пропущены**, 79 наборов.
С Git побайтно совпали 595 файлов рабочего пространства и 34 файла Java и Python.
Проверка моделирует завершение процесса на Linux. Отключение питания и поведение
Windows при сбое не проверены. На Unix синхронизируются также каталоги. Нужны
одна файловая система и один работающий сервер на мир. Данные до создания
снимка могут быть потеряны. Лимит манифеста — 8 МиБ, одной колонки в журнале —
64 МиБ. Журнал не обеспечивает согласованность копии, снятой во время работы.

<a id="item-drops"></a>
### Выпавшие предметы: движение, слияние и перезапуск — 1 января 2027

[Код `9ae757f`](https://github.com/HVHBIGNAME/BCore/commit/9ae757fc8187dcdf23f4b0d20f2ebe22649175c2) ·
[Java-проба](../scripts/migration-26.3/ItemDropReference.java) ·
[Эталон двух версий](../crates/bcore-protocol/data/item_drop_26_3.json) ·
[Результаты, снимки NBT и хэши](metrics/java-client-26_3-item-drops.json)

Сервер хранит до 1024 выпавших стеков в `bcore-items.dat` в корне мира.
Файл gzip NBT содержит `DataVersion`, идентификаторы мира и список `Entities`.
Проверяются версия, сид, реестр, уникальность UUID, типы полей, диапазоны и компоненты.
Повреждённый или чужой файл блокирует загрузку. У каждого предмета постоянный
UUID. При загрузке сервер назначает сетевой ID заново. До первой публикации
своего чанка восстановленный предмет не стареет и не запрашивает генерацию.
После активации отсчёт 6000 тиков идёт и без зрителей.

Изменения количества и владельца попадают в [общий журнал](#save-recovery)
с инвентарями и чанками. Подбор последнего предмета записывает пустой список.
Движение и таймеры сохраняются через 200 активных тиков и при остановке.
В [проверке восстановления](../crates/bcore-protocol/src/blocks/profile/tests/recovery.rs)
количество хлеба у двух игроков, в двух половинах сундука и на земле менялось
так: `[13,0,0,0,0]` → `[1,2,3,3,4]` → `[5,2,3,3,0]`. Для каждой версии добавлены
девять прерываний записи при выбрасывании, шесть при подборе и ещё девять
при повторном восстановлении. С прежними 27 случаями и конфликтом файла
предметов в 26.3 получилось **76 аварийных выходов** за прогон. После каждого
успешного восстановления все 13 предметов остались на месте.

Две независимые JVM каждой версии дали одинаковые результаты внутри версии.
Для каждой версии Rust воспроизвёл 990 шагов по 11 траекториям с допуском
`1e-12` для координат, скорости и расстояния падения. Из 264 ударов восемь
различаются между версиями: при скорости вниз ровно `0.04` на блоке слизи
и белой кровати 776 даёт отскок, 777 останавливает предмет. Отдельно проверены
коэффициенты поверхностей, замедление на мёде и песке душ, 28 глубин воды и
лавы, 14 импульсов и четыре сохранения с загрузкой через нативный NBT.
Все 112 тел пакетов появления и телепортации совпали побайтно с Java.

В 22 из 52 случаев стеки объединились. Поиск проходит после уменьшения задержки
подбора и до увеличения возраста. Он охватывает по полблока с каждой стороны
по X и Z. Требуются одинаковые предметы и компоненты, а сумма должна помещаться
в один стек. При равном размере остаётся второй стек. В [проверке по TCP](../crates/bcore-protocol/tests/block_actions/drops.rs)
два игрока видели объединение 1 + 12, частичный подбор 4 и окончательный подбор 9.
Проверены три перезапуска на каждом протоколе и сохранность обеих чар у поножей
после выбрасывания из окна сундука.

В официальном клиенте 26.3 (`probe17`) игрок выбросил хлеб клавишами Q и Ctrl+Q.
У единого стека в точке `(6.5, 65, 6.93628326529482)` возраст вырос с 40 до 240,
при остановке составил 299 тиков. После перезапуска (`probe18`) у стека были тот
же UUID и координаты, к моменту чтения — возраст 699. Игрок пошёл вперёд, и все
13 единиц вернулись в слот 0. Проверены пять промежуточных снимков предметов,
оба итоговых профиля, оба файла предметов и три снимка экрана. Все 25 BCC
в каждом запуске совпали с исходными. Оба сервера завершились с кодом 0.
При одном игроке и радиусе 2 во всех 19 окнах получено 20 TPS, наибольшее
время работы за тик — 3,43 и 3,87 мс соответственно.

На InstaBox с Git побайтно совпали 604 файла рабочего пространства и 36 скриптов.
Прошли 45 тестов `block_actions` и расширенная проверка из 435 тестов. Полная
проверка release: **1148 прошли, 0 ошибок, 4 пропущены** в 79 наборах.
[Урон предметам от окружения](#item-damage) и [разброс при бросках и смерти](#player-drops)
проверены позднее. Активация и выгрузка по билетам чанков остаются открытыми.
Для 776 проверены JVM и TCP.

<a id="chest-edit"></a>
### Установка и разрушение сундуков — 1 января 2027

[Изменения Level `7f061a2`](https://github.com/HVHBIGNAME/BCore/commit/7f061a236e354251347777cc9eb0c0fdb0108c45) ·
[Игровой тик и протокол `cb83ac9`](https://github.com/HVHBIGNAME/BCore/commit/cb83ac96bfe771884546951719fdc56c73d11b97) ·
[Java-проба](../scripts/migration-26.3/ChestEditReference.java) ·
[Эталон](../crates/bcore-worldgen/tests/data/chest_edit_26_3.json) ·
[Метрика, координаты и хэши](metrics/java-client-26_3-chest-edit.json)

На протоколах 776 и 777 обычный сундук и сундук-ловушку можно поставить любой
рукой. Направление задаёт поворот игрока. Shift при нажатии на боковую грань
позволяет выбрать совместимого соседа. Два разных вида и третий сундук рядом
с парой остаются независимыми. Сервер проверяет пересечение с игроками по форме
новых состояний, включая расширение соседней половины. В выживании при успехе
расходуется один блок. Из затопленного сундука при разрушении восстанавливается
источник воды. Обновления соседей ставят запросы воды с задержкой 5 тиков
в очередь и сохраняют их в BCC. Исполнение этих запросов пока не реализовано.

Изменения затронутых колонок и света получают одну ревизию. Сервер обновляет
снимки блоков для физики и удаляет старые пакеты чанков из кэша. При соединении
и разделении закрываются окна изменённых половин, сбрасывается их сигнал и
прерывается начатая добыча. Повторный STOP не дублирует предметы. В обоих
режимах выпадает содержимое снятой половины, в выживании дополнительно выпадает
сам блок с задержкой подбора 10 тиков. Если все стеки не помещаются в лимит 1024,
операция отклоняется до первой записи. [Проверка лимита](../crates/bcore-protocol/src/blocks/drops/persistence/tests/rejection.rs)
сравнивает слоты, окно, сигнал, кэши, исходные BCC, файл предметов и состояния RNG.

Две JVM каждой версии дали совпадающие результаты. На каждой проверены 1512
установок, включая 528 соединений, 48 состояний, 15 264 вызова `updateShape`,
992 изменения состояния и 7632 запроса воды. В 20 удалениях проверены 86 стеков,
включая повреждённую кирку. Пустой слот тоже расходует три случайных числа для
координат. Совпали размеры частей, координаты и скорости с допуском `1e-12`,
возраст, задержка и следующее значение `nextLong`. Для 10 наград за блок боковая
скорость проверена по диапазону ±0,1. Источник разброса в BCore отделён от
генерации мира и заново инициализируется при запуске. Состояние общего RNG
ванильного сервера при произвольной истории действий не воспроизводилось.

Четыре истории `ProtoChunk` и `LevelChunk` проверяют удаление и повторную
установку. Старый объект после снятия остаётся пустым в исходном ProtoChunk,
а исходный отложенный NBT сохраняет 13 предметов. Новый сундук с тремя предметами
принадлежит Level. При подготовке Java-пробы обнаружено различие стадий мира:
в 26.3 есть `TERRAIN` вместо отдельных `NOISE`, `SURFACE`, `CARVERS`.

Побайтно проверены 57 тел пакетов каждой версии, включая звук установки и ID
состояния в событии 2001. [Три сценария TCP](../crates/bcore-protocol/tests/block_actions/chest_edit.rs)
на каждом протоколе проверили в том числе открытое окно зрителя, разрушение
до первого открытия, сохранность чар и нетронутую таблицу соседней половины.
В [проверке журнала](../crates/bcore-protocol/src/blocks/profile/tests/recovery/chest_edit.rs)
восемь раз прерывали каждую из двух операций, ещё пять раз для каждой операции
прерывали само восстановление. На двух версиях это 52 новых аварийных выхода,
всего 128 за прогон. Проверены оба профиля, обе колонки, хлеб на курсоре,
выдача блока, повторная установка и пустой список после подбора. Эти проверки
моделируют выход процесса на Linux. Отключение питания не проверялось.

В официальном Java-клиенте 26.3 игрок поставил пару в `(15,65,10)` и `(16,65,10)`.
Клавишами 1 и 2 он положил в разные половины 9 единиц хлеба и 4 яйца. После
добычи рукой на земле были хлеб и один сундук. Игрок подобрал их, пройдя вперёд.
После перезапуска одиночный сундук по-прежнему содержал 4 яйца. Игрок поставил
подобранный блок и забрал яйца из общего меню. В конце оба сундука пусты,
в инвентаре 4 яйца и 9 единиц хлеба. Проверены 13 пар снимков BCC, два профиля,
файлы предметов и пять снимков экрана. В первом запуске левая колонка вернулась
к исходным байтам, изменилась только правая. Во втором изменились обе.

На InstaBox с Git совпали 614 файлов рабочего пространства и 38 скриптов.
Расширенная проверка: **445 прошли**. Workspace release: **1164 прошли,
0 ошибок, 4 пропущены**, 79 наборов. Оба сервера завершились с кодом 0.
При одном игроке и радиусе 2 во всех 26 окнах получено 20 TPS. Максимальное
время игровой работы за тик — 12,81 и 13,34 мс. Клиент использовал Vulkan
llvmpipe после отказа OpenGL. Авторизация Realms и диктор в этом офлайн-стенде
недоступны. Для 776 проверены JVM и TCP. Замки, имена, сидящие кошки, полная
симуляция редстоуна и жидкостей остаются открытыми.

<a id="chunk-graph"></a>
### Граф чанков 26.3 и совместимость с 26.2 — 1 января 2027

[Код `83d0871`](https://github.com/HVHBIGNAME/BCore/commit/83d0871d6013e1ba0a8cf1a481d59191c55d80c9) ·
[Java-проба](../scripts/migration-26.3/ChunkGraphReference.java) ·
[Эталон обеих версий](../crates/bcore-worldgen/tests/data/chunk_graph_26_3.json) ·
[Метрика и хэши](metrics/chunk-graph-26_3.json) · [Воспроизведение](../scripts/migration-26.3/README.md#chunk-graphs)

В 26.3 у чанка **10 стадий**. После `BIOMES` один запрос `TERRAIN` последовательно
рассчитывает шум, строит поверхность и вырезает пещеры. Только после завершения
всех трёх операций сервер фиксирует карты высот генерации и открывает результат
для `FEATURES`. У 26.2 остались **12 стадий**, включая отдельные `NOISE`,
`SURFACE` и `CARVERS`. Если запрошенной стадии нет в версии мира, запрос
отклоняется до загрузки колонок, создания билетов и выбора потока-владельца.
При несовпадении версии даже одной сохранённой колонки отклоняется весь набор.

Для обеих версий результаты двух независимых JVM совпали. С Java сверены
44 шага графов генерации и загрузки, 266 запросов радиусов, 28 обращений
к таблицам соседей и 512 уровней билетов. Билет уровня 35 разрешает дойти
до `TERRAIN` в 26.3 и до `CARVERS` в 26.2. Зависимости нового `FULL` охватывают
23×23 чанка на первых двух стадиях, 7×7 на следующих двух, 5×5 для `TERRAIN`,
3×3 для `FEATURES` и инициализации света. Затем остаётся центральный чанк.
У `FULL` в графе загрузки максимальный радиус равен одному чанку.

В [интеграционном тесте](../crates/bcore-protocol/tests/chunk_26_3_native.rs)
сервер дважды воспроизвёл [порядок 25 источников FEATURES](../crates/bcore-protocol/data/feature_sources_26_3.json):
синхронно и через `NativeChunkRequests`. В каждом запуске расхождений с Java
**0 из 884 736**. Это одни и те же девять чанков: сид `846692123413862008`,
`generate-structures=false`, `setworldspawn -8 128 8`. Отдельно проверены
повторный запрос в ходе `TERRAIN`, сбой этой стадии, сохранение старого Proto
после `FULL`, ограничения чтения и записи, а также совпадение биомов, высот
и порядка отметок постобработки между двумя путями.

На InstaBox побайтно совпали 616 файлов рабочего пространства и 40 скриптов.
Release-проверка: **1173 прошли, 0 ошибок, 4 пропущены**, 79 наборов. Пропущены
JVM-тест плагина, два бенчмарка и тест с внешними данными мира. При загрузке
сохранённой колонки покрытие остаётся `Partial` с нулём попыток генерации.
Остаются регистрация и выгрузка чанков по билетам, тики, восстановление истории
и сравнение на других сидах, со структурами и при другом порядке запросов.

<a id="item-damage"></a>
### Урон выпавшим предметам — 1 января 2027

[Код `c0f82de`](https://github.com/HVHBIGNAME/BCore/commit/c0f82de9018a9de54e274c12230f68106804e388) ·
[Java-проба](../scripts/migration-26.3/ItemDamageReference.java) ·
[Эталон](../crates/bcore-protocol/data/item_damage_26_3.json) ·
[Метрика, снимки NBT и хэши](metrics/java-client-26_3-item-damage.json) ·
[Воспроизведение](../scripts/migration-26.3/README.md#damage-to-dropped-items)

У выпавшего стека 5 единиц здоровья. За контакт огонь и кактус отнимают 1,
огонь душ — 2, лава — 4. У каждого задетого блока огня или лавы свой вызов
урона. Перед движением сервер проверяет остаток времени горения и обновляет
флаг для клиента. Контакт с огнём устанавливает таймер минимум на 160 тиков,
с лавой — на 300. Вне лавы при положительном остатке, кратном 20, предмет
теряет ещё одну единицу здоровья. Вода и рыхлый снег тушат огонь. Изменение
видимого флага после контакта приходит на следующий тик. Смертельный урон
исключает слияние и подбор. Если стеки объединились, у оставшегося стека
сохраняются собственные здоровье и таймеры горения и замерзания.

В `bcore-items.dat` сервер записывает `Health` и `Fire` как `Short`, ненулевой
`TicksFrozen` как `Int`. Изменение здоровья, начало и конец горения или замерзания
попадают в ближайший доступный снимок. Для промежуточных значений таймеров
действует интервал 200 активных тиков, при остановке сохраняется последний тик.
Старые записи со здоровьем 5 и таймером 0 читаются. Более ранние сборки могут
отклонить обновлённые значения. Перед обновлением сделайте копию остановленного мира.

Два запуска JVM каждой версии дали одинаковые результаты. Проверено 1536 типов
непустых стеков 26.2 и 1657 типов 26.3. У обеих версий одинаковые 16 огнестойких
предметов. У звезды Нижнего мира есть отдельная защита от взрывов. На этом
этапе Rust использует общие предметы. На каждой версии сверены 105 прямых
ударов, 288 сочетаний контактов, 252 начальных состояния таймеров, 60 траекторий
из 903 шагов с допуском `1e-12`, 72 проверки слияния (33 успешны), шесть
записей с повторной загрузкой и 14 тел пакетов. Повторный захват прежнего
эталона `item_drop_26_3.json` дал те же байты.

[Четыре сценария TCP](../crates/bcore-protocol/tests/block_actions/item_damage.rs)
на каждом протоколе проверяют двух зрителей, удаление без подбора, флаги,
синхронизацию скорости, звуки, тушение и перезапуск. В [тесте восстановления](../crates/bcore-protocol/src/blocks/profile/tests/recovery/item_damage.rs)
игрок с 10 единицами хлеба стоит в пределах подбора ещё трёх. Если последний
удар приходится на тик окончания задержки, инвентарь не меняется. В случае
тушения в нём становится 13 единиц. В обоих случаях сохранённый список предметов
пуст. Для воспламенения, уничтожения и подбора после тушения проверены по шесть
прерываний записи и по три прерывания восстановления на версию. Это 54 новых
аварийных выхода, **182 за прогон**. Каждый мир открывался повторно дважды.

В официальном клиенте 26.3 (`probe21`) игрок семь раз нажал Ctrl+Q. Огонь и
лава уничтожили по стеку хлеба, огонь душ уничтожил звёзды Нижнего мира,
кактус — незеритовые слитки. Ещё три слитка прошли через лаву с полным здоровьем.
Хлеб, попавший в воду после огня, сохранил 3 единицы здоровья. Сухой стек
при остановке имел 2 единицы здоровья и 128 тиков горения. После запуска копии
мира (`probe22`) первая запись содержала те же три UUID. У сухого стека
оставались 1 единица здоровья и 119 тиков горения. Через 20 тиков он исчез.
Игрок подобрал три слитка и три единицы хлеба. Экран инвентаря, ответ `/data`
и итоговый профиль совпали. Все 25 колонок каждого запуска остались прежними.

В этих двух сессиях при одном игроке и радиусе 2 все 29 окон показали 20 TPS.
Максимум игровой работы за тик — 3,40 и 3,06 мс. Оба сервера завершились с кодом 0.
Клиент использовал Vulkan llvmpipe после отказа OpenGL. В офлайн-режиме были
недоступны профиль Microsoft и Realms, в системе отсутствовала библиотека диктора.
GUI протокола 776 и аварии питания не проверялись. Стенд использует неподвижные
жидкости и неизменный рыхлый снег. [Течение воды и лавы](#item-flow) проверено
позднее. Взрывы, произвольные компоненты защиты и полный набор частиц остаются открытыми.

На InstaBox с Git совпали 621 файл рабочего пространства и 42 скрипта до и после
проверки. Прошли 50 целевых тестов и 52 теста `block_actions`. Полный release:
**1186 прошли, 0 ошибок, 4 пропущены** в 79 наборах. Пропущены JVM-тест плагина,
два бенчмарка и проверка мира с внешними данными.
