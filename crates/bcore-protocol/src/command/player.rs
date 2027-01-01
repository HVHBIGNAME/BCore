//! Parse only the player targets and arguments the gameplay owner can apply.
use super::{CommandContext, CommandOutcome, Effect};
use crate::blocks::Status;
use crate::chunk_store::ChunkStoreVersion;
use crate::gameplay::{Difficulty, GameMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XpUnit {
    Points,
    Levels,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XpChange {
    Set(i32),
    Add(i32),
    Query,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlayerCommand {
    Spawn,
    Mode(GameMode),
    Difficulty(Option<Difficulty>),
    Teleport([f64; 3]),
    TeleportFacing([f64; 3], [f32; 2]),
    Inspect(Option<&'static str>),
    Give {
        item: u32,
        count: u32,
    },
    Clear {
        item: Option<u32>,
        limit: u32,
    },
    Kill,
    Experience {
        change: XpChange,
        unit: XpUnit,
    },
    GiveEffect {
        status: Status,
        ticks: i32,
        amplifier: u8,
        visible: bool,
    },
    ClearEffect(Option<Status>),
}

type Result<T> = std::result::Result<T, &'static str>;

const DATA_FIELDS: &[&str] = &[
    "Pos",
    "Rotation",
    "OnGround",
    "Health",
    "Air",
    "Fire",
    "TicksFrozen",
    "foodLevel",
    "foodSaturationLevel",
    "foodExhaustionLevel",
    "XpLevel",
    "XpP",
    "XpTotal",
    "playerGameType",
    "SelectedItemSlot",
    "Inventory",
];

fn teleport(coords: &[&str]) -> Result<PlayerCommand> {
    let mut destination = [0.; 3];
    for (slot, text) in destination.iter_mut().zip(coords) {
        *slot = text.parse().map_err(|_| "Некорректная координата")?;
    }
    if !crate::world::valid_position(destination) {
        return Err("Координаты за границами мира");
    }
    if let [_, _, _, yaw, pitch] = coords {
        let angle = |text: &str| {
            text.parse::<f32>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or("Некорректный угол")
        };
        let rotation = [angle(yaw)? % 360., angle(pitch)?.clamp(-90., 90.)];
        return Ok(PlayerCommand::TeleportFacing(destination, rotation));
    }
    Ok(PlayerCommand::Teleport(destination))
}

fn item(name: &str, version: ChunkStoreVersion) -> Result<u32> {
    let key = if name.contains(':') {
        name.to_owned()
    } else {
        format!("minecraft:{name}")
    };
    match version {
        ChunkStoreVersion::V26_2 => bcore_registry::registry_id("ITEM", &key),
        ChunkStoreVersion::V26_3 => bcore_registry::gameplay_item_id(&key),
    }
    .filter(|&id| id != 0)
    .ok_or("Неизвестный предмет")
}

fn status(name: &str) -> Result<Status> {
    Status::parse(name).ok_or("Эффект пока не поддерживается")
}

fn xp(args: &[&str]) -> Result<PlayerCommand> {
    let usage = "Использование: /xp <add|set|query> <игрок> [число] [points|levels]";
    let (change, unit) = match args {
        ["query", _, unit] => (XpChange::Query, *unit),
        [action @ ("set" | "add"), _, value, tail @ ..] if tail.len() <= 1 => {
            let amount = value.parse::<i32>().map_err(|_| usage)?;
            if !(-1_000_000..=1_000_000).contains(&amount) || (*action == "set" && amount < 0) {
                return Err("Недопустимое количество опыта (предел: 1 000 000)");
            }
            let change = if *action == "set" {
                XpChange::Set(amount)
            } else {
                XpChange::Add(amount)
            };
            (change, tail.first().copied().unwrap_or("points"))
        }
        _ => return Err(usage),
    };
    let unit = match unit {
        "levels" => XpUnit::Levels,
        "points" => XpUnit::Points,
        _ => return Err(usage),
    };
    Ok(PlayerCommand::Experience { change, unit })
}

fn give_effect(name: &str, extra: &[&str]) -> Result<PlayerCommand> {
    let status = status(name)?;
    let ticks = match extra.first().copied() {
        None => {
            if status.instant() {
                1
            } else {
                600
            }
        }
        Some("infinite") => -1,
        Some(value) => {
            let n = value
                .parse::<i32>()
                .ok()
                .filter(|n| (1..=1_000_000).contains(n))
                .ok_or("Длительность эффекта: 1–1 000 000 или infinite")?;
            if status.instant() {
                n
            } else {
                n * 20
            }
        }
    };
    let amplifier = extra
        .get(1)
        .copied()
        .unwrap_or("0")
        .parse()
        .map_err(|_| "Усилитель эффекта: 0–255")?;
    let hide = extra
        .get(2)
        .copied()
        .unwrap_or("false")
        .parse::<bool>()
        .map_err(|_| "Скрыть частицы: true или false")?;
    Ok(PlayerCommand::GiveEffect {
        status,
        ticks,
        amplifier,
        visible: !hide,
    })
}

fn intent<'a>(
    name: &str,
    args: &[&'a str],
    version: ChunkStoreVersion,
) -> Result<(&'a str, PlayerCommand)> {
    let target = |index| args.get(index).copied().unwrap_or("@s");
    match (name, args) {
        ("spawn", []) => Ok(("@s", PlayerCommand::Spawn)),
        ("gamemode" | "gm", [mode] | [mode, _]) => {
            let mode = GameMode::parse(mode).ok_or("Неизвестный режим игры")?;
            Ok((target(1), PlayerCommand::Mode(mode)))
        }
        ("gamemode" | "gm", _) => {
            Err("Usage: /gamemode <survival|creative|adventure|spectator> [player]")
        }
        ("tp" | "teleport", [_, _, _] | [_, _, _, _, _]) => Ok(("@s", teleport(args)?)),
        ("tp" | "teleport", [who, _, _, _] | [who, _, _, _, _, _]) => {
            Ok((who, teleport(&args[1..])?))
        }
        ("data", ["get", "entity", who]) => Ok((who, PlayerCommand::Inspect(None))),
        ("data", ["get", "entity", who, field]) => {
            let key = DATA_FIELDS
                .iter()
                .find(|name| *name == field)
                .copied()
                .ok_or("Поле игрока не поддерживается")?;
            Ok((who, PlayerCommand::Inspect(Some(key))))
        }
        ("kill", [] | [_]) => Ok((target(0), PlayerCommand::Kill)),
        ("give", [who, key] | [who, key, _]) => {
            let count = args
                .get(2)
                .copied()
                .unwrap_or("1")
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=6400).contains(n))
                .ok_or("Количество: 1–6400")?;
            Ok((
                who,
                PlayerCommand::Give {
                    item: item(key, version)?,
                    count,
                },
            ))
        }
        ("clear", _) if args.len() <= 3 => {
            let item = args.get(1).map(|key| item(key, version)).transpose()?;
            let limit = args
                .get(2)
                .map(|v| v.parse::<u32>())
                .transpose()
                .map_err(|_| "Некорректное количество")?
                .unwrap_or(u32::MAX);
            Ok((target(0), PlayerCommand::Clear { item, limit }))
        }
        ("xp" | "experience", _) => Ok((target(1), xp(args)?)),
        ("effect", ["clear", ..]) if args.len() <= 3 => Ok((
            target(1),
            PlayerCommand::ClearEffect(args.get(2).map(|name| status(name)).transpose()?),
        )),
        ("effect", ["give", who, key, tail @ ..]) if tail.len() <= 3 => {
            Ok((who, give_effect(key, tail)?))
        }
        _ => Err("Неверные аргументы. Используйте /help для справки"),
    }
}

pub(super) fn parse(name: &str, rest: &str, ctx: &CommandContext<'_>) -> CommandOutcome {
    if name == "difficulty" {
        let mode = if rest.is_empty() {
            None
        } else if let Some(mode) = Difficulty::parse(rest) {
            Some(mode)
        } else {
            return CommandOutcome::error("Сложность: peaceful, easy, normal, hard");
        };
        return CommandOutcome::default().with_effect(Effect::Difficulty(mode));
    }
    let parts: Vec<_> = rest.split_whitespace().take(7).collect();
    let (target, command) = match intent(name, &parts, ctx.version) {
        Ok(intent) => intent,
        Err(message) => return CommandOutcome::error(message),
    };
    let who = if target == "@s" {
        if ctx.is_console {
            return CommandOutcome::error("В консоли нужно указать имя игрока");
        }
        ctx.sender_name
    } else {
        target
    };
    let Some(name) = ctx.online.iter().find(|n| n.eq_ignore_ascii_case(who)) else {
        return CommandOutcome::error("Укажите имя игрока в сети или @s");
    };
    CommandOutcome::default().with_effect(Effect::Player {
        name: name.clone(),
        command,
    })
}
