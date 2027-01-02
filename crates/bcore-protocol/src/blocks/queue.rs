//! Bounded connection-to-tick request queue with shutdown cancellation.
use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TryRecvError, TrySendError};
use std::sync::Mutex;

use super::packets::BlockPacket;
use crate::command::RuleCommand;
use crate::game_rules::WeatherCommand;
use crate::gameplay::{Difficulty, GameMode};
use crate::packet::PacketError;
use crate::shared::{PlayerHandle, ServerState};
use crate::world::Movement;
use crate::world_state::WorldError;

pub(super) const MAX_PENDING_ACTIONS: usize = 512;
const PER_CONNECTION: usize = 128;

#[derive(Debug, Clone, Copy)]
pub(crate) enum WorldCommand {
    Rule(RuleCommand),
    Weather(WeatherCommand),
    SetDayTime(i64),
    Difficulty(Option<Difficulty>),
    Stop,
}

#[derive(Debug, Clone)]
pub(crate) enum GameAction {
    Block(BlockPacket),
    Move(Movement),
    Mode(GameMode),
    Confirm(i32, Option<Movement>),
    Loaded,
    World(WorldCommand),
    /// Resolve successful sender feedback after any earlier /gamerule.
    Feedback(Vec<u8>),
    Command {
        source: Option<crate::shared::PlayerId>,
        command: crate::command::PlayerCommand,
    },
}

impl From<BlockPacket> for GameAction {
    fn from(packet: BlockPacket) -> Self {
        Self::Block(packet)
    }
}

#[derive(Debug)]
pub(super) struct QueuedAction {
    pub player: PlayerHandle,
    pub action: GameAction,
    pub reply: Sender<Result<(), WorldError>>,
}

#[derive(Debug)]
pub(super) enum Work {
    Player(QueuedAction),
    Console(WorldCommand),
}

#[derive(Debug)]
pub(crate) struct BlockQueue {
    tx: SyncSender<Work>,
    rx: Mutex<Receiver<Work>>,
}

/// Connection-local completions; receiving another frame never waits for a tick.
#[derive(Default)]
pub(crate) struct PendingActions {
    replies: VecDeque<Receiver<Result<(), WorldError>>>,
}

impl PendingActions {
    pub(crate) fn submit(
        &mut self,
        server: &ServerState,
        player: &PlayerHandle,
        action: impl Into<GameAction>,
    ) -> Result<(), PacketError> {
        self.poll()?;
        if self.replies.len() >= PER_CONNECTION {
            return Err(PacketError::Malformed("gameplay action queue full"));
        }
        self.replies
            .push_back(server.blocks.submit(server, player, action)?);
        Ok(())
    }

    pub(crate) fn poll(&mut self) -> Result<(), PacketError> {
        while let Some(reply) = self.replies.front() {
            match reply.try_recv() {
                Ok(outcome) => {
                    self.replies.pop_front();
                    outcome.map_err(std::io::Error::other)?;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    return Err(PacketError::Malformed("gameplay owner stopped"));
                }
            }
        }
        Ok(())
    }
}

impl Default for BlockQueue {
    fn default() -> Self {
        let (tx, rx) = mpsc::sync_channel(MAX_PENDING_ACTIONS);
        Self {
            tx,
            rx: Mutex::new(rx),
        }
    }
}

impl BlockQueue {
    pub(crate) fn submit(
        &self,
        server: &ServerState,
        player: &PlayerHandle,
        action: impl Into<GameAction>,
    ) -> Result<Receiver<Result<(), WorldError>>, PacketError> {
        if server.is_shutting_down() || player.is_kicked() || !server.has_player(player) {
            return Err(PacketError::Malformed("inactive gameplay connection"));
        }
        let (tx, rx) = mpsc::channel();
        let work = QueuedAction {
            player: player.clone(),
            action: action.into(),
            reply: tx,
        };
        self.enqueue(Work::Player(work))?;
        Ok(rx)
    }

    pub(crate) fn console(&self, command: WorldCommand) -> Result<(), PacketError> {
        self.enqueue(Work::Console(command))
    }

    fn enqueue(&self, work: Work) -> Result<(), PacketError> {
        self.tx.try_send(work).map_err(|e| match e {
            TrySendError::Full(_) => PacketError::Malformed("gameplay action queue full"),
            TrySendError::Disconnected(_) => PacketError::Malformed("gameplay owner stopped"),
        })
    }

    pub(super) fn pop(&self) -> Option<Work> {
        match self.rx.lock().expect("gameplay queue lock").try_recv() {
            Ok(work) => Some(work),
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => None,
        }
    }

    pub(crate) fn cancel_pending(&self) {
        while let Some(work) = self.pop() {
            let Work::Player(work) = work else { continue };
            // The socket may have closed while it was waiting for the owner.
            let _ = work
                .reply
                .send(Err(WorldError::Mutation("gameplay owner stopped")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_actions_are_bounded_and_owner_cancellation_resolves_every_reply() {
        let server = ServerState::default();
        let player = server.join("Builder", [1; 16]);
        let mut replies = Vec::new();
        for _ in 0..MAX_PENDING_ACTIONS {
            replies.push(
                server
                    .blocks
                    .submit(&server, &player, BlockPacket::Carried { slot: 0 })
                    .unwrap(),
            );
        }
        assert!(matches!(
            server
                .blocks
                .submit(&server, &player, BlockPacket::Carried { slot: 0 }),
            Err(PacketError::Malformed("gameplay action queue full"))
        ));
        server.blocks.cancel_pending();
        for reply in replies {
            assert!(matches!(
                reply.try_recv(),
                Ok(Err(WorldError::Mutation("gameplay owner stopped")))
            ));
        }
        server.leave(player.id);
        assert!(server
            .blocks
            .submit(&server, &player, BlockPacket::Carried { slot: 0 })
            .is_err());
    }
}
