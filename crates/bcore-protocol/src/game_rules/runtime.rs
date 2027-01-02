//! Rule changes, clock updates and join corrections use the same publication
//! lock. Only inert copies leave the gameplay thread for disk I/O.
use std::sync::{Mutex, MutexGuard};

use super::{Rule, RuleCommand, Values};
use crate::gameplay::{encode_entity_event, encode_game_state_change, Difficulty, WorldClock};
use crate::join::PLAY_LOGIN_ENTITY_ID;
use crate::shared::{PlayerId, ServerState};

const CLOCK_SAVE_INTERVAL: i64 = 200;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct SettingsSnapshot {
    pub(super) weather: super::weather::Weather,
    pub(super) values: Values,
    pub(super) clock: WorldClock,
    pub(super) difficulty: Difficulty,
    pub(super) revision: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LoginRules {
    pub reduced_debug_info: bool,
    pub show_death_screen: bool,
    pub limited_crafting: bool,
}

impl SettingsSnapshot {
    fn login(&self) -> LoginRules {
        LoginRules {
            reduced_debug_info: self.values.enabled(Rule::ReducedDebugInfo),
            show_death_screen: !self.values.enabled(Rule::ImmediateRespawn),
            limited_crafting: self.values.enabled(Rule::LimitedCrafting),
        }
    }

    fn clock_packet(&self, include_end: bool) -> Vec<u8> {
        self.clock
            .sync(self.values.enabled(Rule::AdvanceTime), include_end)
    }

    fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
}

impl LoginRules {
    fn changes(self, next: Self) -> Vec<u8> {
        let mut frames = Vec::new();
        if self.reduced_debug_info != next.reduced_debug_info {
            let event = if next.reduced_debug_info { 22 } else { 23 };
            frames.extend(encode_entity_event(PLAY_LOGIN_ENTITY_ID, event));
        }
        if self.show_death_screen != next.show_death_screen {
            frames.extend(encode_game_state_change(
                11,
                u8::from(!next.show_death_screen) as f32,
            ));
        }
        if self.limited_crafting != next.limited_crafting {
            frames.extend(encode_game_state_change(
                12,
                u8::from(next.limited_crafting) as f32,
            ));
        }
        frames
    }
}

#[derive(Debug, Default)]
struct State {
    current: SettingsSnapshot,
    admitted: bool,
    saved_revision: u64,
    saved_game_time: i64,
}

#[derive(Debug, Default)]
pub(crate) struct LiveSettings(Mutex<State>);

impl LiveSettings {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().expect("world settings lock")
    }

    pub(crate) fn initialize(&self, snapshot: SettingsSnapshot) {
        let mut state = self.lock();
        // The listener validates the same store again. Preserve any changes
        // made by the embedder between World::open and listener startup.
        if !state.admitted {
            state.current = snapshot;
            state.saved_game_time = snapshot.clock.game_time;
            state.admitted = true;
        }
    }

    pub(crate) fn enabled(&self, rule: Rule) -> bool {
        self.lock().current.values.enabled(rule)
    }

    pub(crate) fn snapshot(&self, shutdown: bool) -> Option<SettingsSnapshot> {
        let state = self.lock();
        let elapsed = state.current.clock.game_time - state.saved_game_time;
        (state.current.revision != state.saved_revision
            || elapsed >= CLOCK_SAVE_INTERVAL
            || shutdown && elapsed > 0)
            .then_some(state.current)
    }

    pub(crate) fn saved(&self, written: &SettingsSnapshot) {
        let mut state = self.lock();
        state.saved_revision = written.revision;
        state.saved_game_time = written.clock.game_time;
    }
}

impl ServerState {
    pub(crate) fn rule(&self, rule: Rule) -> bool {
        self.world().settings().enabled(rule)
    }

    pub(crate) fn login_rules(&self) -> LoginRules {
        self.world().settings().lock().current.login()
    }

    /// Play Login precedes registration. Cover mutations in that gap and queue
    /// the current clock before releasing the same lock used by broadcasters.
    pub(crate) fn sync_login_rules(&self, player: PlayerId, sent: LoginRules) {
        let state = self.world().settings().lock();
        let mut frames = sent.changes(state.current.login());
        frames.extend(state.current.clock_packet(true));
        frames.extend(state.current.weather.login());
        self.send_to(player, &frames);
    }

    pub(crate) fn apply_weather(&self, source: Option<PlayerId>, command: super::WeatherCommand) {
        let (feedback, log) = {
            let mut state = self.world().settings().lock();
            state.current.weather.apply(command, self.world().seed());
            state.current.changed();
            (
                state.current.values.enabled(Rule::SendCommandFeedback),
                state.current.values.enabled(Rule::LogAdminCommands),
            )
        };
        if let Some(player) = source {
            if feedback {
                self.send_to(player, &super::command::weather_packet(command.key()));
            }
        } else {
            println!("[BCore] {}", command.console());
        }
        let sender = source.and_then(|id| self.player(id));
        let name = sender.as_ref().map_or("Server", |p| p.name.as_str());
        if source.is_some() && log {
            println!("[BCore] [{name}: {}]", command.console());
        }
        if feedback {
            let notice = super::command::weather_notice(name, command.key());
            for other in self.players() {
                if Some(other.id) != source && self.is_op(&other.name) {
                    self.send_to(other.id, &notice);
                }
            }
        }
    }

    pub(crate) fn apply_rule(&self, source: Option<PlayerId>, command: RuleCommand) {
        let (reply, feedback) = {
            let mut state = self.world().settings().lock();
            let current = &mut state.current;
            let before = current.login();
            let reply = command.apply(self.world().version(), &mut current.values);
            if reply.changed {
                current.changed();
                let update = if command.rule == Rule::AdvanceTime {
                    current.clock_packet(true)
                } else {
                    before.changes(current.login())
                };
                if !update.is_empty() {
                    self.broadcast(&update);
                }
            }
            // Java checks the player's command source after the assignment.
            (reply, current.values.enabled(Rule::SendCommandFeedback))
        };
        if let Some(player) = source {
            if feedback || reply.key == "commands.gamerule.not_set" {
                self.send_to(player, &reply.packet());
            }
        } else {
            println!("[BCore] {}", reply.console());
        }
    }

    pub fn clock_snapshot(&self) -> WorldClock {
        self.world().settings().lock().current.clock
    }

    pub fn send_clock(&self, player: PlayerId) {
        let state = self.world().settings().lock();
        let mut frames = state.current.clock_packet(true);
        frames.extend(state.current.weather.login());
        self.send_to(player, &frames);
    }

    pub fn tick_clock(&self) -> WorldClock {
        let mut state = self.world().settings().lock();
        let current = &mut state.current;
        current
            .clock
            .tick(current.values.enabled(Rule::AdvanceTime));
        let mut frames = current.clock_packet(true);
        frames.extend(current.weather.tick(
            current.values.enabled(Rule::AdvanceWeather),
            self.world().seed(),
        ));
        self.broadcast(&frames);
        current.clock
    }

    pub fn set_day_time(&self, ticks: i64) {
        let mut state = self.world().settings().lock();
        let current = &mut state.current;
        if current.clock.overworld_time != ticks {
            current.clock.overworld_time = ticks;
            current.changed();
        }
        self.broadcast(&current.clock_packet(false));
    }

    pub fn difficulty(&self) -> Difficulty {
        self.world().settings().lock().current.difficulty
    }

    pub fn set_difficulty(&self, difficulty: Difficulty) {
        let mut state = self.world().settings().lock();
        if state.current.difficulty != difficulty {
            state.current.difficulty = difficulty;
            state.current.changed();
        }
        self.broadcast(&difficulty.packet());
    }
}
