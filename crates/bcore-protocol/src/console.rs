//! stdin console for commands executed with server operator privileges.

use std::io::{self, BufRead};
use std::thread;

use crate::blocks::WorldCommand;
use crate::command::{self, CommandContext, Destination, Effect};
use crate::shared::SharedServer;

/// Start a detached stdin reader. Each non-empty line is executed as `Server`.
pub fn start(server: SharedServer) {
    thread::Builder::new()
        .name("bcore-console".into())
        .spawn(move || {
            let stdin = io::stdin();
            for line in stdin.lock().lines() {
                let Ok(line) = line else { break };
                execute_line(&server, &line);
                if server.is_shutting_down() {
                    break;
                }
            }
        })
        .expect("spawn console thread");
}

fn execute_line(server: &SharedServer, line: &str) {
    let command_text = line.trim_start().trim_start_matches('/').trim_start();
    if command_text.is_empty() {
        return;
    }
    let online = server.player_names();
    let ctx = CommandContext {
        sender_name: "Server",
        version: server.world().version(),
        online: &online,
        max_players: crate::join::MAX_PLAYERS,
        seed: server.world().seed(),
        is_console: true,
        is_op: true,
    };
    let outcome = command::execute(command_text, &ctx);
    for packet in &outcome.packets {
        match packet.destination {
            Destination::Sender => {
                if let Some(text) = &packet.console_text {
                    println!("[BCore] {text}");
                }
            }
            Destination::Others | Destination::Everyone => server.broadcast(&packet.bytes),
        }
    }
    for effect in &outcome.effects {
        match effect {
            Effect::Player { name, command } => {
                if let Some(target) = server.find_by_name(name) {
                    let action = crate::blocks::GameAction::Command {
                        source: None,
                        command: *command,
                    };
                    if let Err(error) = server.blocks.submit(server, &target, action) {
                        eprintln!("[BCore] {error}");
                    }
                } else {
                    eprintln!("[BCore] Игрок {name} вышел с сервера");
                }
            }
            Effect::Difficulty(mode) => queue(server, WorldCommand::Difficulty(*mode)),
            Effect::GameRule(rule) => queue(server, WorldCommand::Rule(*rule)),
            Effect::Weather(weather) => queue(server, WorldCommand::Weather(*weather)),
            Effect::BanList(page) => {
                println!("[BCore] {}", server.ban_page(*page).unwrap_or_else(|e| e))
            }
            Effect::Whisper { target, message } => {
                println!("[BCore] {}", server.whisper("Server", target, message))
            }
            Effect::SetBan { name, reason } => {
                println!(
                    "[BCore] {}",
                    server
                        .ban_feedback(name, reason.as_deref())
                        .unwrap_or_else(|e| e)
                )
            }
            Effect::Kick(name) => {
                if let Some(player) = server.find_by_name(name) {
                    player.kick();
                }
            }
            Effect::Stop => queue(server, WorldCommand::Stop),
            Effect::SetOp { name, op } => {
                if *op {
                    server.add_op(name);
                } else {
                    server.remove_op(name);
                }
                server.save_ops();
            }
            Effect::SetDayTime(ticks) => queue(server, WorldCommand::SetDayTime(*ticks)),
        }
    }
}

fn queue(server: &SharedServer, command: WorldCommand) {
    if let Err(error) = server.blocks.console(command) {
        eprintln!("[BCore] {error}");
        if matches!(command, WorldCommand::Stop) {
            server.request_shutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_rules::Rule;

    #[test]
    fn stop_follows_accepted_world_commands_and_prevents_later_changes() {
        let server = SharedServer::default();
        let mut owner = crate::blocks::BlockOwner::new(&server).unwrap();
        execute_line(&server, "/gamerule keep_inventory true");
        execute_line(&server, "stop");
        execute_line(&server, "gamerule keep_inventory false");
        assert!(!server.is_shutting_down());
        owner.tick(&server).unwrap();
        assert!(server.is_shutting_down());
        assert!(server.rule(Rule::KeepInventory));
        owner.finish(&server).unwrap();
    }

    #[test]
    fn a_full_queue_cannot_lock_the_console_out_of_shutdown() {
        let server = SharedServer::default();
        while server.blocks.console(WorldCommand::SetDayTime(1)).is_ok() {}
        execute_line(&server, "stop");
        assert!(server.is_shutting_down());
    }

    #[test]
    fn slash_is_optional() {
        assert_eq!("help", "/help".trim_start_matches('/'));
    }
}
