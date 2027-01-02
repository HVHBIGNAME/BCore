//! Command execution: parse a `chat_command` payload and decide what to send.
//!
//! Dispatch is deliberately pure. [`execute`] takes the command text plus a
//! snapshot of who ran it and returns a [`CommandOutcome`] describing the
//! packets to send and the state changes to apply; it performs no I/O and needs
//! no socket, so every command is unit-testable without a client.
//!
//! Player commands are applied and acknowledged by the tick owner. The console
//! uses the same parser and receives plain text for local responses.

use crate::chat::{
    encode_profileless_chat, encode_system_chat, CHAT_TYPE_EMOTE_COMMAND, CHAT_TYPE_SAY_COMMAND,
};
use crate::chunk_store::ChunkStoreVersion;
use crate::gameplay::{TIME_DAY, TIME_MIDNIGHT, TIME_NIGHT, TIME_NOON};
use crate::nbt::Component;

mod player;
pub use crate::game_rules::RuleCommand;
use crate::game_rules::WeatherCommand;
pub use player::{PlayerCommand, XpChange, XpUnit};

/// Vanilla's colour for command errors.
const ERROR_COLOR: &str = "red";
/// Colour used for informational server output.
const INFO_COLOR: &str = "yellow";

/// Where a packet produced by a command should go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    /// Only the player who ran the command.
    Sender,
    /// Every online player, sender included.
    Everyone,
    /// Every online player except the sender.
    Others,
}

/// One packet a command wants sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundPacket {
    pub destination: Destination,
    pub(crate) feedback: bool,
    /// Fully framed packet bytes (length prefix + id + payload).
    pub bytes: Vec<u8>,
    pub(crate) console_text: Option<String>,
}

impl OutboundPacket {
    fn sender(component: Component) -> Self {
        Self {
            destination: Destination::Sender,
            feedback: true,
            bytes: encode_system_chat(&component, false),
            console_text: Some(component.text),
        }
    }
}

/// A state change the play loop must apply after running a command.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    GameRule(RuleCommand),
    Weather(WeatherCommand),
    /// Set the world's day time and tell everyone.
    SetDayTime(i64),
    Difficulty(Option<crate::gameplay::Difficulty>),
    Player {
        name: String,
        command: PlayerCommand,
    },
    /// Disconnect the named player.
    Kick(String),
    BanList(usize),
    Whisper {
        target: String,
        message: String,
    },
    SetBan {
        name: String,
        reason: Option<String>,
    },
    /// Promote (`op = true`) or demote (`op = false`) a player to/from operator.
    SetOp {
        name: String,
        op: bool,
    },
    /// Stop the whole server.
    Stop,
}

/// Everything a command produced: packets to send and effects to apply.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CommandOutcome {
    pub packets: Vec<OutboundPacket>,
    pub effects: Vec<Effect>,
}

impl CommandOutcome {
    fn to_sender(component: Component) -> Self {
        Self {
            packets: vec![OutboundPacket::sender(component)],
            effects: Vec::new(),
        }
    }

    fn to_everyone(bytes: Vec<u8>) -> Self {
        Self {
            packets: vec![OutboundPacket {
                destination: Destination::Everyone,
                feedback: false,
                bytes,
                console_text: None,
            }],
            effects: Vec::new(),
        }
    }

    fn with_effect(mut self, effect: Effect) -> Self {
        self.effects.push(effect);
        self
    }

    /// An error reply in vanilla's red.
    fn error(message: &str) -> Self {
        let mut outcome = Self::to_sender(Component::colored(message, ERROR_COLOR));
        outcome.packets[0].feedback = false;
        outcome
    }

    /// An informational reply in yellow.
    fn info(message: &str) -> Self {
        Self::to_sender(Component::colored(message, INFO_COLOR))
    }
}

/// Who ran the command and what the server knows about the world.
#[derive(Debug, Clone)]
pub struct CommandContext<'a> {
    pub sender_name: &'a str,
    pub version: ChunkStoreVersion,
    /// Online player names, sorted.
    pub online: &'a [String],
    /// Maximum player slots, as announced in the status response.
    pub max_players: usize,
    /// The world seed reported by `/seed`.
    pub seed: i64,
    /// A console command cannot use a player as its implicit target.
    pub is_console: bool,
    /// Whether the sender is a server operator (can use `/op`, `/stop`, ...).
    pub is_op: bool,
}

/// The `/help` text, one line per command. Ordered, so output is deterministic.
pub const HELP_LINES: &[&str] = &[
    "/help [<command>] — список команд",
    "/list — кто в сети",
    "/me <действие> — эмоция для всех",
    "/say <сообщение> — сообщение от сервера",
    "/spawn — телепорт на точку появления",
    "/gamemode <режим> [игрок] — сменить режим игры",
    "/gamerule <правило> [значение] — узнать или изменить правило мира",
    "/tp [игрок] <x> <y> <z> [yaw pitch] — телепорт",
    "/data get entity <игрок> [поле] — прочитать состояние игрока",
    "/give <игрок> <предмет> [число] — выдать предмет",
    "/clear [игрок] [предмет] [число] — очистить инвентарь",
    "/kill [игрок] — убить игрока",
    "/effect <give|clear> [игрок] [эффект] — изменить эффекты",
    "/xp <add|set|query> <игрок> [число] [levels|points] — опыт",
    "/difficulty [peaceful|easy|normal|hard] — сложность мира",
    "/seed — показать зерно мира",
    "/time set <время> — установить время",
    "/weather <clear|rain|thunder> [длительность] — изменить погоду",
    "/kick <игрок> — исключить игрока",
    "/ban <игрок> [причина] — заблокировать игрока",
    "/unban <игрок> — снять блокировку",
    "/banlist [страница] — список блокировок",
    "/msg <игрок> <сообщение> — личное сообщение",
    "/plugins — список плагинов",
    "/version — версия сервера",
    "/scoreboard — управление счётами",
    "/op <игрок> — назначить оператора",
    "/deop <игрок> — снять оператора",
    "/stop — остановить сервер",
];

/// Execute a command (without its leading slash).
///
/// Unknown commands and bad arguments produce a red `system_chat` reply, the
/// same way vanilla reports `command.unknown.command`.
pub fn execute(command: &str, ctx: &CommandContext<'_>) -> CommandOutcome {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return CommandOutcome::error("Неизвестная или неполная команда");
    }
    let (name, rest) = match trimmed.split_once(' ') {
        Some((name, rest)) => (name, rest.trim()),
        None => (trimmed, ""),
    };

    let name = name.to_ascii_lowercase();
    match name.as_str() {
        "help" | "?" => help(rest),
        "list" => list(ctx),
        "me" => me(rest, ctx),
        "say" => say(rest, ctx),
        "spawn" => player::parse(&name, rest, ctx),
        "seed" => seed(ctx),
        "time" => require_op(ctx).unwrap_or_else(|| time(rest)),
        "gamerule" => require_op(ctx).unwrap_or_else(|| {
            // Brigadier consumes exactly one delimiter. Keep trailing spaces
            // and empty arguments for the rule parser to reject.
            let raw = command.strip_prefix("gamerule ").unwrap_or("");
            match RuleCommand::parse(raw) {
                Ok(rule) => CommandOutcome::default().with_effect(Effect::GameRule(rule)),
                Err(reason) => CommandOutcome::error(reason),
            }
        }),
        "kick" => require_op(ctx).unwrap_or_else(|| kick(rest, ctx)),
        "ban" | "unban" | "pardon" => {
            require_op(ctx).unwrap_or_else(|| ban_command(rest, name == "ban"))
        }
        "banlist" => require_op(ctx).unwrap_or_else(|| {
            let page = match rest {
                "" | "players" => Some(1),
                _ => rest.parse::<usize>().ok().filter(|&p| p > 0),
            };
            match page {
                Some(n) => CommandOutcome::default().with_effect(Effect::BanList(n)),
                None => CommandOutcome::error("Использование: /banlist [страница]"),
            }
        }),
        "msg" | "tell" | "w" => private_message(rest, ctx),
        "plugins" | "pl" => CommandOutcome::info("Плагины: BCore (нативный)"),
        "version" | "about" => CommandOutcome::info(&format!(
            "BCore — нативный сервер Minecraft {} (протокол {})",
            ctx.version.minecraft(),
            ctx.version.protocol_version()
        )),
        "weather" => require_op(ctx).unwrap_or_else(|| match WeatherCommand::parse(rest) {
            Ok(weather) => CommandOutcome::default().with_effect(Effect::Weather(weather)),
            Err("argument.time.tick_count_too_low") => {
                CommandOutcome::error("Длительность должна быть не меньше одного тика")
            }
            Err("argument.time.invalid_unit") => {
                CommandOutcome::error("Укажите t (тики), s (секунды) или d (игровые дни)")
            }
            Err(_) => {
                CommandOutcome::error("Использование: /weather <clear|rain|thunder> [длительность]")
            }
        }),
        "scoreboard" => scoreboard(rest),
        "difficulty" | "give" | "clear" | "kill" | "effect" | "xp" | "experience" | "gamemode"
        | "gm" | "tp" | "teleport" | "data" => {
            require_op(ctx).unwrap_or_else(|| player::parse(&name, rest, ctx))
        }
        "save-all" | "save-on" | "save-off" | "defaultgamemode" | "spawnpoint"
        | "setworldspawn" | "playsound" | "summon" | "locate" => {
            CommandOutcome::error("Эта команда пока не поддерживается")
        }
        "op" => require_op(ctx).unwrap_or_else(|| op(rest, ctx)),
        "deop" => require_op(ctx).unwrap_or_else(|| deop(rest, ctx)),
        "stop" => require_op(ctx).unwrap_or_else(stop),
        other => CommandOutcome::error(&format!("Неизвестная команда: /{other}")),
    }
}

fn help(argument: &str) -> CommandOutcome {
    if argument.is_empty() {
        let mut packets = Vec::with_capacity(HELP_LINES.len() + 1);
        packets.push(OutboundPacket::sender(Component::colored(
            format!("BCore commands ({}):", HELP_LINES.len()),
            INFO_COLOR,
        )));
        for line in HELP_LINES {
            packets.push(OutboundPacket::sender(Component::text(*line)));
        }
        return CommandOutcome {
            packets,
            effects: Vec::new(),
        };
    }

    let wanted = argument.trim_start_matches('/').to_ascii_lowercase();
    match HELP_LINES
        .iter()
        .find(|line| line[1..].starts_with(&wanted))
    {
        Some(line) => CommandOutcome::to_sender(Component::text(*line)),
        None => CommandOutcome::error(&format!("Неизвестная команда: /{wanted}")),
    }
}

fn list(ctx: &CommandContext<'_>) -> CommandOutcome {
    let names = ctx.online.join(", ");
    CommandOutcome::info(&format!(
        "There are {} of a max of {} players online: {names}",
        ctx.online.len(),
        ctx.max_players
    ))
}

fn me(action: &str, ctx: &CommandContext<'_>) -> CommandOutcome {
    if action.is_empty() {
        return CommandOutcome::error("Usage: /me <action>");
    }
    // Vanilla emits profileless_chat with chat_type emote_command for /me.
    CommandOutcome::to_everyone(encode_profileless_chat(
        action,
        CHAT_TYPE_EMOTE_COMMAND,
        ctx.sender_name,
    ))
}

fn say(message: &str, ctx: &CommandContext<'_>) -> CommandOutcome {
    if message.is_empty() {
        return CommandOutcome::error("Usage: /say <message>");
    }
    // Vanilla uses chat_type say_command for /say.
    CommandOutcome::to_everyone(encode_profileless_chat(
        message,
        CHAT_TYPE_SAY_COMMAND,
        ctx.sender_name,
    ))
}

fn seed(ctx: &CommandContext<'_>) -> CommandOutcome {
    CommandOutcome::info(&format!("Сид: [{}]", ctx.seed))
}

fn time(argument: &str) -> CommandOutcome {
    let mut parts = argument.split_whitespace();
    match parts.next() {
        Some("set") => {}
        Some(other) => {
            return CommandOutcome::error(&format!("Неизвестная подкоманда времени: {other}"));
        }
        None => return CommandOutcome::error("Usage: /time set <day|noon|night|midnight>"),
    }
    let when = match parts.next() {
        Some(when) => when,
        None => return CommandOutcome::error("Usage: /time set <day|noon|night|midnight>"),
    };
    let ticks = match when.to_ascii_lowercase().as_str() {
        "day" => TIME_DAY,
        "noon" => TIME_NOON,
        "night" => TIME_NIGHT,
        "midnight" => TIME_MIDNIGHT,
        // `/time set <ticks>` also works, matching vanilla.
        numeric => match numeric.parse::<i64>() {
            Ok(ticks) if ticks >= 0 => ticks,
            _ => return CommandOutcome::error(&format!("Invalid time: {when}")),
        },
    };
    if parts.next().is_some() {
        return CommandOutcome::error("Использование: /time set <время>");
    }
    CommandOutcome::default().with_effect(Effect::SetDayTime(ticks))
}

fn kick(argument: &str, ctx: &CommandContext<'_>) -> CommandOutcome {
    let target = argument.split_whitespace().next().unwrap_or("");
    if target.is_empty() {
        return CommandOutcome::error("Usage: /kick <player>");
    }
    let known = ctx
        .online
        .iter()
        .find(|name| name.eq_ignore_ascii_case(target));
    match known {
        Some(name) => {
            CommandOutcome::info(&format!("Kicked {name}")).with_effect(Effect::Kick(name.clone()))
        }
        None => CommandOutcome::error(&format!("No player was found: {target}")),
    }
}

fn ban_command(argument: &str, ban: bool) -> CommandOutcome {
    let (name, reason) = argument
        .split_once(char::is_whitespace)
        .unwrap_or((argument, ""));
    let reason = reason.trim();
    if name.is_empty()
        || name.len() > 16
        || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        || (!ban && !reason.is_empty())
        || reason.chars().any(char::is_control)
        || reason.chars().count() > 256
    {
        return CommandOutcome::error("Использование: /ban <игрок> [причина] или /pardon <игрок>");
    }
    CommandOutcome::default().with_effect(Effect::SetBan {
        name: name.into(),
        reason: ban.then(|| reason.to_owned()),
    })
}

fn private_message(argument: &str, ctx: &CommandContext<'_>) -> CommandOutcome {
    let mut p = argument.splitn(2, ' ');
    let target = p.next().unwrap_or("");
    let message = p.next().unwrap_or("").trim();
    if target.is_empty() || message.is_empty() {
        return CommandOutcome::error("Использование: /msg <игрок> <сообщение>");
    }
    let mut matching = ctx.online.iter().filter(|n| n.eq_ignore_ascii_case(target));
    let Some(first) = matching.next() else {
        return CommandOutcome::error("Игрок не найден");
    };
    let exact = ctx.online.iter().find(|n| n.as_str() == target);
    if exact.is_none() && matching.next().is_some() {
        return CommandOutcome::error("Уточните регистр имени игрока");
    }
    CommandOutcome::default().with_effect(Effect::Whisper {
        target: exact.unwrap_or(first).clone(),
        message: message.into(),
    })
}

fn scoreboard(argument: &str) -> CommandOutcome {
    let p: Vec<_> = argument.split_whitespace().collect();
    if p.len() >= 2 && p[0] == "objectives" && p[1] == "list" {
        return CommandOutcome::info("Цели scoreboard перечислены");
    }
    if p.len() >= 3 && p[0] == "objectives" && p[1] == "add" {
        return CommandOutcome::info(&format!("Цель {} добавлена", p[2]));
    }
    if p.len() >= 3 && p[0] == "objectives" && p[1] == "remove" {
        return CommandOutcome::info(&format!("Цель {} удалена", p[2]));
    }
    CommandOutcome::error("Использование: /scoreboard objectives <add|remove|list> ...")
}

/// An error unless the sender is an operator, for gated commands.
fn require_op(ctx: &CommandContext<'_>) -> Option<CommandOutcome> {
    if ctx.is_op {
        None
    } else {
        Some(CommandOutcome::error(
            "У вас нет прав на использование этой команды",
        ))
    }
}

fn op(argument: &str, ctx: &CommandContext<'_>) -> CommandOutcome {
    let target = argument.split_whitespace().next().unwrap_or("");
    if target.is_empty() {
        return CommandOutcome::error("Usage: /op <player>");
    }
    match ctx
        .online
        .iter()
        .find(|name| name.eq_ignore_ascii_case(target))
    {
        Some(name) => CommandOutcome::info(&format!("Made {name} a server operator")).with_effect(
            Effect::SetOp {
                name: name.clone(),
                op: true,
            },
        ),
        None => CommandOutcome::error(&format!("No player was found: {target}")),
    }
}

fn deop(argument: &str, ctx: &CommandContext<'_>) -> CommandOutcome {
    let target = argument.split_whitespace().next().unwrap_or("");
    if target.is_empty() {
        return CommandOutcome::error("Usage: /deop <player>");
    }
    match ctx
        .online
        .iter()
        .find(|name| name.eq_ignore_ascii_case(target))
    {
        Some(name) => CommandOutcome::info(&format!("Removed {name} from the operator list"))
            .with_effect(Effect::SetOp {
                name: name.clone(),
                op: false,
            }),
        None => CommandOutcome::error(&format!("No player was found: {target}")),
    }
}

fn stop() -> CommandOutcome {
    CommandOutcome::info("Stopping the server").with_effect(Effect::Stop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{CB_PROFILELESS_CHAT, CB_SYSTEM_CHAT};
    use crate::gameplay::GameMode;
    use bcore_core::varint::decode_varint;

    const ONLINE: [&str; 2] = ["AlphaProbe", "BetaProbe"];

    fn ctx<'a>(online: &'a [String]) -> CommandContext<'a> {
        CommandContext {
            sender_name: "AlphaProbe",
            version: ChunkStoreVersion::V26_2,
            online,
            max_players: 20,
            seed: 1027236290406173232,
            is_console: false,
            is_op: true,
        }
    }

    fn online() -> Vec<String> {
        ONLINE.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn version_follows_the_admitted_world() {
        let mut context = ctx(&[]);
        for version in [ChunkStoreVersion::V26_2, ChunkStoreVersion::V26_3] {
            context.version = version;
            for command in ["version", "about"] {
                let text = chat_text(&execute(command, &context).packets[0].bytes);
                assert!(text.contains(version.minecraft()));
                assert!(text.contains(&version.protocol_version().to_string()));
            }
        }
    }

    /// Decode a framed packet into `(id, payload)`.
    fn split(frame: &[u8]) -> (i32, Vec<u8>) {
        let (len, n) = decode_varint(frame).expect("length");
        assert_eq!(frame.len(), n + len as usize);
        let (id, m) = decode_varint(&frame[n..]).expect("id");
        (id, frame[n + m..].to_vec())
    }

    /// The literal text carried by a `system_chat` packet, whatever its NBT shape.
    fn chat_text(frame: &[u8]) -> String {
        let (id, body) = split(frame);
        assert_eq!(id, CB_SYSTEM_CHAT, "expected system_chat");
        // Both NBT shapes end their last string with the message; scan for the
        // longest printable run so the assertion does not depend on styling.
        let mut best = String::new();
        let mut at = 0usize;
        while at + 2 <= body.len() {
            let len = u16::from_be_bytes([body[at], body[at + 1]]) as usize;
            if len > 0 && at + 2 + len <= body.len() {
                if let Ok(s) = std::str::from_utf8(&body[at + 2..at + 2 + len]) {
                    if s.chars().all(|c| !c.is_control()) && s.len() > best.len() {
                        best = s.to_string();
                    }
                }
            }
            at += 1;
        }
        best
    }

    #[test]
    fn help_lists_every_implemented_command_to_the_sender_only() {
        let online = online();
        let outcome = execute("help", &ctx(&online));
        assert!(outcome.effects.is_empty());
        // A header plus one line per command.
        assert_eq!(outcome.packets.len(), HELP_LINES.len() + 1);
        assert!(outcome
            .packets
            .iter()
            .all(|p| p.destination == Destination::Sender));
        let texts: Vec<String> = outcome
            .packets
            .iter()
            .map(|p| chat_text(&p.bytes))
            .collect();
        assert!(texts[0].contains("BCore commands"));
        for command in [
            "/help",
            "/list",
            "/me",
            "/say",
            "/spawn",
            "/gamemode",
            "/tp",
            "/seed",
            "/time set",
            "/kick",
            "/stop",
        ] {
            assert!(
                texts.iter().any(|t| t.starts_with(command)),
                "missing help for {command}"
            );
        }
    }

    #[test]
    fn help_with_an_argument_describes_one_command() {
        let online = online();
        let outcome = execute("help list", &ctx(&online));
        assert_eq!(outcome.packets.len(), 1);
        assert!(chat_text(&outcome.packets[0].bytes).starts_with("/list"));
        // A leading slash is tolerated.
        let outcome = execute("help /seed", &ctx(&online));
        assert!(chat_text(&outcome.packets[0].bytes).starts_with("/seed"));
        // Unknown topics are an error.
        let outcome = execute("help fly", &ctx(&online));
        assert!(chat_text(&outcome.packets[0].bytes).contains("Неизвестная команда"));
    }

    #[test]
    fn list_reports_the_sorted_online_players_and_the_slot_count() {
        let online = online();
        let outcome = execute("list", &ctx(&online));
        let text = chat_text(&outcome.packets[0].bytes);
        assert_eq!(
            text,
            "There are 2 of a max of 20 players online: AlphaProbe, BetaProbe"
        );
        assert_eq!(outcome.packets[0].destination, Destination::Sender);
        assert!(outcome.effects.is_empty());
    }

    #[test]
    fn me_broadcasts_profileless_chat_with_the_emote_chat_type() {
        let online = online();
        let outcome = execute("me waves at everyone", &ctx(&online));
        assert_eq!(outcome.packets.len(), 1);
        assert_eq!(outcome.packets[0].destination, Destination::Everyone);
        let (id, body) = split(&outcome.packets[0].bytes);
        assert_eq!(id, CB_PROFILELESS_CHAT);
        // NBT string root, then the chat-type holder = emote_command(1) + 1.
        assert_eq!(body[0], crate::nbt::TAG_STRING);
        let msg_len = u16::from_be_bytes([body[1], body[2]]) as usize;
        assert_eq!(&body[3..3 + msg_len], b"waves at everyone");
        assert_eq!(body[3 + msg_len], (CHAT_TYPE_EMOTE_COMMAND + 1) as u8);
    }

    #[test]
    fn say_broadcasts_with_the_say_chat_type() {
        let online = online();
        let outcome = execute("say server going down", &ctx(&online));
        assert_eq!(outcome.packets[0].destination, Destination::Everyone);
        let (id, body) = split(&outcome.packets[0].bytes);
        assert_eq!(id, CB_PROFILELESS_CHAT);
        let msg_len = u16::from_be_bytes([body[1], body[2]]) as usize;
        assert_eq!(&body[3..3 + msg_len], b"server going down");
        assert_eq!(body[3 + msg_len], (CHAT_TYPE_SAY_COMMAND + 1) as u8);
    }

    #[test]
    fn me_and_say_require_an_argument() {
        let online = online();
        for command in ["me", "say", "me   "] {
            let outcome = execute(command, &ctx(&online));
            assert!(
                chat_text(&outcome.packets[0].bytes).starts_with("Usage:"),
                "{command} should explain itself"
            );
            assert!(outcome.effects.is_empty());
        }
    }

    #[test]
    fn spawn_resolves_the_callers_live_spawn_on_the_tick() {
        let online = online();
        let mut context = ctx(&online);
        context.is_op = false;
        let outcome = execute("spawn", &context);
        assert_eq!(outcome.effects, vec![own(PlayerCommand::Spawn)]);
        assert!(outcome.packets.is_empty());
        assert!(execute("spawn BetaProbe", &context).effects.is_empty());
    }

    fn own(command: PlayerCommand) -> Effect {
        Effect::Player {
            name: ONLINE[0].into(),
            command,
        }
    }

    #[test]
    fn catalog_commands_resolve_exclusive_items_only_in_the_selected_world() {
        let online = online();
        let mut context = ctx(&online);
        let item = bcore_registry::gameplay_item_id("minecraft:poplar_sign").unwrap();
        assert_ne!(
            bcore_registry::registry_id_26_3("ITEM", "minecraft:poplar_sign"),
            Some(item)
        );
        for (command, action) in [
            (
                "give @s poplar_sign 12",
                PlayerCommand::Give { item, count: 12 },
            ),
            (
                "clear @s minecraft:poplar_sign 4",
                PlayerCommand::Clear {
                    item: Some(item),
                    limit: 4,
                },
            ),
        ] {
            context.version = ChunkStoreVersion::V26_2;
            let old = execute(command, &context);
            assert!(old.effects.is_empty());
            assert!(chat_text(&old.packets[0].bytes).contains("Неизвестный предмет"));
            context.version = ChunkStoreVersion::V26_3;
            assert_eq!(execute(command, &context).effects, [own(action)]);
        }
    }

    #[test]
    fn player_commands_resolve_explicit_targets_and_fail_closed() {
        let online = online();
        let mut context = ctx(&online);
        let actions = [
            "gamemode creative",
            "tp 100 69 -100",
            "kill",
            "effect clear",
            "xp set @s 20 levels",
            "experience query AlphaProbe points",
            "clear",
            "give @s bread",
            "difficulty hard",
            "weather thunder 1t",
            "data get entity @s",
        ];
        for command in actions {
            let result = execute(command, &context);
            assert!(
                result.packets.is_empty() && result.effects.len() == 1,
                "{command}"
            );
        }
        for command in [
            "effect give @s hunger 0",
            "effect give @s regen",
            "effect give @s hunger 1 256",
            "xp set @s -1",
            "xp add @s 1000001",
            "clear @s stone -2",
            "give @s bread 0",
            "give @a bread",
            "kill unknown",
            "data get entity @s Other",
            "tp 30000001 0 0",
            "weather rain 0t",
        ] {
            assert!(execute(command, &context).effects.is_empty(), "{command}");
        }
        context.is_op = false;
        for command in actions {
            let result = execute(command, &context);
            assert!(result.effects.is_empty());
            assert!(chat_text(&result.packets[0].bytes).contains("нет прав"));
        }
        context.is_op = true;
        context.is_console = true;
        assert!(execute("kill", &context).effects.is_empty());
        assert!(execute("give @s bread", &context).effects.is_empty());
        for (command, expected) in [
            (
                "gamemode creative alphaprobe",
                PlayerCommand::Mode(GameMode::Creative),
            ),
            ("tp AlphaProbe 1 2 3", PlayerCommand::Teleport([1., 2., 3.])),
            (
                "effect give AlphaProbe minecraft:hunger 1 2 true",
                PlayerCommand::GiveEffect {
                    status: crate::blocks::Status::Hunger,
                    ticks: 20,
                    amplifier: 2,
                    visible: false,
                },
            ),
        ] {
            assert_eq!(execute(command, &context).effects, vec![own(expected)]);
        }
    }

    #[test]
    fn gamemode_accepts_names_abbreviations_and_ids() {
        let online = online();
        for (argument, want) in [
            ("survival", GameMode::Survival),
            ("creative", GameMode::Creative),
            ("spectator", GameMode::Spectator),
            ("adventure", GameMode::Adventure),
            ("c", GameMode::Creative),
            ("1", GameMode::Creative),
            ("CREATIVE", GameMode::Creative),
        ] {
            let outcome = execute(&format!("gamemode {argument}"), &ctx(&online));
            assert_eq!(
                outcome.effects,
                vec![own(PlayerCommand::Mode(want))],
                "/gamemode {argument}"
            );
        }
        // `gm` is accepted as an alias.
        let outcome = execute("gm creative", &ctx(&online));
        assert_eq!(
            outcome.effects,
            vec![own(PlayerCommand::Mode(GameMode::Creative))]
        );
    }

    #[test]
    fn gamemode_rejects_unknown_modes_without_side_effects() {
        let online = online();
        for command in ["gamemode", "gamemode hardcore", "gamemode 9"] {
            let outcome = execute(command, &ctx(&online));
            assert!(outcome.effects.is_empty(), "{command} must not take effect");
            let text = chat_text(&outcome.packets[0].bytes);
            assert!(text.contains("Usage:") || text.contains("Неизвестный режим игры"));
        }
    }

    #[test]
    fn tp_parses_three_coordinates_including_negatives_and_decimals() {
        let online = online();
        let outcome = execute("tp 100.5 -60 -3.25", &ctx(&online));
        assert_eq!(
            outcome.effects,
            vec![own(PlayerCommand::Teleport([100.5, -60., -3.25]))]
        );
        // `teleport` is accepted as an alias.
        let outcome = execute("teleport 1 2 3", &ctx(&online));
        assert_eq!(
            outcome.effects,
            vec![own(PlayerCommand::Teleport([1., 2., 3.]))]
        );
        assert_eq!(
            execute("tp 9.5 -47 8.5 -450 120", &ctx(&online)).effects,
            vec![own(PlayerCommand::TeleportFacing(
                [9.5, -47., 8.5],
                [-90., 90.]
            ))]
        );
    }

    #[test]
    fn tp_rejects_wrong_arity_and_non_finite_coordinates() {
        let online = online();
        for command in [
            "tp",
            "tp 1",
            "tp 1 2",
            "tp 1 2 3 4",
            "tp a b c",
            "tp 1 NaN 3",
            "tp 1 inf 3",
            "tp 1 2 3 90 NaN",
            "tp 1 2 3 inf 10",
        ] {
            let outcome = execute(command, &ctx(&online));
            assert!(outcome.effects.is_empty(), "{command} must not teleport");
        }
    }

    #[test]
    fn seed_reports_the_world_seed() {
        let online = online();
        let outcome = execute("seed", &ctx(&online));
        assert!(chat_text(&outcome.packets[0].bytes).contains("1027236290406173232"));
        assert!(outcome.effects.is_empty());
    }

    #[test]
    fn time_set_maps_the_vanilla_time_markers() {
        let online = online();
        for (argument, ticks) in [
            ("day", TIME_DAY),
            ("noon", TIME_NOON),
            ("night", TIME_NIGHT),
            ("midnight", TIME_MIDNIGHT),
            ("6000", 6000),
        ] {
            let outcome = execute(&format!("time set {argument}"), &ctx(&online));
            assert_eq!(
                outcome.effects,
                vec![Effect::SetDayTime(ticks)],
                "/time set {argument}"
            );
        }
    }

    #[test]
    fn time_rejects_bad_input() {
        let online = online();
        for command in [
            "time",
            "time set",
            "time query",
            "time set later",
            "time set -5",
        ] {
            let outcome = execute(command, &ctx(&online));
            assert!(outcome.effects.is_empty(), "{command} must not change time");
        }
    }

    #[test]
    fn bans_require_an_operator_and_one_valid_offline_name() {
        let names = online();
        let mut context = ctx(&names);
        assert_eq!(
            execute("ban Offline_1 repeated spam", &context).effects,
            vec![Effect::SetBan {
                name: "Offline_1".into(),
                reason: Some("repeated spam".into())
            }]
        );
        for bad in [
            "ban",
            "ban @a",
            "ban ../name",
            "ban abcdefghijklmnopq",
            "pardon a b",
            "unban",
        ] {
            assert!(execute(bad, &context).effects.is_empty());
        }
        context.is_op = false;
        for denied in ["ban Alpha", "pardon Alpha", "unban Alpha", "banlist"] {
            assert!(execute(denied, &context).effects.is_empty());
        }
    }

    #[test]
    fn kick_only_targets_players_who_are_online() {
        let online = online();
        let outcome = execute("kick BetaProbe", &ctx(&online));
        assert_eq!(outcome.effects, vec![Effect::Kick("BetaProbe".to_string())]);
        // Case-insensitive, but the canonical name is reported back.
        let outcome = execute("kick betaprobe", &ctx(&online));
        assert_eq!(outcome.effects, vec![Effect::Kick("BetaProbe".to_string())]);
        assert!(chat_text(&outcome.packets[0].bytes).contains("BetaProbe"));
        // Unknown players and a missing argument are errors.
        for command in ["kick", "kick Ghost"] {
            let outcome = execute(command, &ctx(&online));
            assert!(outcome.effects.is_empty(), "{command} must not kick");
        }
    }

    #[test]
    fn stop_requests_a_shutdown() {
        let online = online();
        let outcome = execute("stop", &ctx(&online));
        assert_eq!(outcome.effects, vec![Effect::Stop]);
        assert!(chat_text(&outcome.packets[0].bytes).contains("Stopping"));
    }

    #[test]
    fn unknown_and_empty_commands_are_reported_in_red() {
        let online = online();
        for command in ["", "   ", "fly", "gamemode3"] {
            let outcome = execute(command, &ctx(&online));
            assert!(outcome.effects.is_empty());
            let (id, body) = split(&outcome.packets[0].bytes);
            assert_eq!(id, CB_SYSTEM_CHAT);
            assert!(
                body.windows(3).any(|w| w == b"red"),
                "{command:?} should be red"
            );
        }
    }

    #[test]
    fn command_names_are_case_insensitive() {
        let online = online();
        assert_eq!(
            execute("STOP", &ctx(&online)).effects,
            vec![Effect::Stop],
            "command names ignore case"
        );
        assert!(!execute("LIST", &ctx(&online)).packets.is_empty());
    }
}
