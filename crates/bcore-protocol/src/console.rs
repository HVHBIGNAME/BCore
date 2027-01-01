//! stdin console for commands executed with server operator privileges.

use std::io::{self, BufRead};
use std::thread;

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
    let command_text = line.trim().trim_start_matches('/').trim();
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
            Effect::Difficulty(mode) => {
                if let Some(mode) = mode {
                    server.set_difficulty(*mode);
                }
                println!("[BCore] Сложность: {:?}", server.difficulty());
            }
            Effect::BanList(page) => println!("[BCore] {}", server.ban_page(*page)),
            Effect::Whisper { target, message } => {
                println!("[BCore] {}", server.whisper("Server", target, message))
            }
            Effect::SetBan { name, reason } => {
                println!("[BCore] {}", server.ban_feedback(name, reason.as_deref()))
            }
            Effect::Kick(name) => {
                if let Some(player) = server.find_by_name(name) {
                    player.kick();
                }
            }
            Effect::Stop => server.request_shutdown(),
            Effect::SetOp { name, op } => {
                if *op {
                    server.add_op(name);
                } else {
                    server.remove_op(name);
                }
                server.save_ops();
            }
            Effect::SetDayTime(ticks) => server.set_day_time(*ticks),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn slash_is_optional() {
        assert_eq!("help", "/help".trim_start_matches('/'));
    }
}
