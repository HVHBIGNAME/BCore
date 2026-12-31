//! Only the owner of a gameplay tick commits a move. The socket advertises
//! desired coordinates and receives absolute corrections with a fresh ID.
use super::{bindings, collision, contact::Travel, life::Damage, PlayerContext};
use crate::gameplay::GameMode;
use crate::shared::PlayerHandle;
use crate::world::{chunk_coord, encode_position, Movement};
use crate::world_state::PublishedBlocks;

const EPSILON: f64 = 1.0e-7;
const MAX_STEP: f64 = 0.6;
const JUMP: f64 = 0.42f32 as f64;
const GRAVITY_GRACE: u8 = 6;

#[derive(Debug, Clone, Default)]
pub(super) struct PlayerMotion {
    pub shift: bool,
    crouching: bool,
    pub sprinting: bool,
    pub(super) fall: f64,
    pub(super) velocity_y: f64,
    pub(super) rise: f64,
    stalled: u8,
    tick_start: Option<[f64; 3]>,
    pub travel: Travel,
}

impl PlayerMotion {
    pub fn sneaking(&self) -> bool {
        self.crouching
    }

    pub fn in_lava(&mut self) {
        self.fall *= 0.5;
        self.rise = 0.;
        self.stalled = 0;
    }

    fn landed(&mut self) {
        self.fall = 0.;
        self.velocity_y = 0.;
        self.rise = 0.;
        self.stalled = 0;
    }
}

fn air_velocity(vy: f64, slow: bool) -> f64 {
    let gravity = if slow && vy <= 0. { 0.01 } else { 0.08 };
    (vy - gravity) * f64::from(0.98f32)
}

fn movement_cost([dx, _, dz]: [f64; 3], sprint: bool) -> f32 {
    if !sprint {
        return 0.;
    }
    let cm = ((dx * dx + dz * dz).sqrt() as f32 * 100.).round();
    0.1f32 * cm * 0.01
}

fn jump_cost(sprint: bool) -> f32 {
    if sprint {
        0.2
    } else {
        0.05
    }
}

fn fall_damage(distance: f64, scale: f32) -> i32 {
    ((distance + 1.0e-6 - 3.) * f64::from(scale)).floor() as i32
}

fn landing(block: &str, distance: f64, shift: bool) -> Option<(f64, f32)> {
    match block {
        "minecraft:slime_block" if shift => None,
        "minecraft:slime_block" => Some((distance, 0.)),
        "minecraft:honey_block" | "minecraft:hay_block" => Some((distance, 0.2)),
        "minecraft:straw_bed" => Some((distance, 1.)),
        "minecraft:shelf_mushroom" => Some((distance * 0.5, 1.)),
        name if name.ends_with("_bed") => Some((distance * 0.5, 1.)),
        _ => Some((distance, 1.)),
    }
}

fn state_name(state: u32) -> &'static str {
    bcore_worldgen::block_predicate::catalog()
        .block(state)
        .expect("published state")
        .0
}

impl PlayerContext {
    fn issue_position(&mut self, vy: f64) -> Vec<u8> {
        let id = self.next_teleport;
        self.next_teleport = id.wrapping_add(1).max(1);
        self.pending_teleport = Some(id);
        self.interaction_epoch = self.interaction_epoch.wrapping_add(1);
        encode_position(id, self.position, self.rotation, vy)
    }

    pub(super) fn teleport(&mut self, to: [f64; 3]) -> Vec<u8> {
        self.position = to;
        self.grounded = false;
        self.motion = PlayerMotion::default();
        self.terrain_epoch = self.terrain_epoch.wrapping_add(1);
        self.loaded = Default::default();
        self.issue_position(0.)
    }

    fn correct_motion(&mut self, player: &PlayerHandle) {
        if self.ready() {
            let velocity = if self.grounded {
                0.
            } else {
                self.motion.velocity_y
            };
            player.outbox.push(&self.issue_position(velocity));
        }
    }

    pub(super) fn set_shift(&mut self, shift: bool, blocks: &PublishedBlocks<'_>) {
        self.motion.shift = shift;
        if shift || self.game_mode == GameMode::Spectator {
            self.motion.crouching = shift && self.game_mode != GameMode::Spectator;
        } else if self.motion.crouching {
            let bounds = bindings::player_bounds();
            let standing = collision::Aabb::at(self.position, bounds.width, bounds.height);
            if collision::sweep(
                blocks.version(),
                |p| blocks.loaded_block(p),
                standing,
                [0.; 3],
            )
            .is_some_and(|m| !m.inside)
            {
                self.motion.crouching = false;
            }
        }
    }

    fn sweep(&self, blocks: &PublishedBlocks<'_>, delta: [f64; 3]) -> Option<collision::Motion> {
        // Check subscription even above the build limit, where the shape query
        // has no cells to visit. Movement cannot request a remote column.
        let half = bindings::player_bounds().width * 0.5;
        for x in [
            self.position[0] + delta[0] - half,
            self.position[0] + delta[0] + half,
        ] {
            for z in [
                self.position[2] + delta[2] - half,
                self.position[2] + delta[2] + half,
            ] {
                if !self.loaded.contains(&(chunk_coord(x), chunk_coord(z))) {
                    return None;
                }
            }
        }
        if self.game_mode == GameMode::Spectator {
            return Some(collision::Motion {
                delta,
                order: collision::axis_order(delta),
                grounded: false,
                support: None,
                inside: false,
            });
        }
        collision::sweep(
            blocks.version(),
            |p| {
                if self.has_chunk(p) {
                    blocks.loaded_block(p)
                } else {
                    None
                }
            },
            self.body(),
            delta,
        )
    }

    fn in_liquid(&self, blocks: &PublishedBlocks<'_>) -> bool {
        self.contact(blocks).is_some_and(|here| here.body.liquid())
    }

    pub(super) fn move_player(
        &mut self,
        movement: Movement,
        blocks: &PublishedBlocks<'_>,
        player: &PlayerHandle,
    ) {
        if !self.ready() {
            return;
        }
        if let Some([yaw, pitch]) = movement.rotation {
            self.rotation = [yaw % 360., pitch.clamp(-90., 90.)];
        }
        let Some(to) = movement.position else { return };
        let from = self.position;
        let start = *self.motion.tick_start.get_or_insert(from);
        let delta: [f64; 3] = std::array::from_fn(|i| to[i] - from[i]);
        let distance = |base: [f64; 3]| (0..3).map(|i| (to[i] - base[i]).powi(2)).sum::<f64>();
        if distance(start) > 100. || distance(from) > 100. {
            self.correct_motion(player);
            return;
        }
        let Some(step) = self.sweep(blocks, delta) else {
            self.correct_motion(player);
            return;
        };
        if self.game_mode.takes_damage() && step.delta[1] > EPSILON && !self.in_liquid(blocks) {
            let max_rise = if self.grounded && step.grounded {
                MAX_STEP
            } else {
                JUMP + 0.01
            };
            if step.delta[1] > max_rise || self.motion.rise + step.delta[1] > 1.26 {
                self.correct_motion(player);
                return;
            }
        }
        let clipped = (0..3).any(|i| (step.delta[i] - delta[i]).abs() > EPSILON);
        self.commit_move(step, blocks, player);
        if clipped {
            self.correct_motion(player);
        }
    }

    fn commit_move(
        &mut self,
        step: collision::Motion,
        blocks: &PublishedBlocks<'_>,
        player: &PlayerHandle,
    ) {
        let was_grounded = self.grounded;
        let body = self.body();
        let wet = if self.game_mode == GameMode::Spectator {
            false
        } else if step.delta == [0.; 3] {
            self.contact(blocks).is_some_and(|here| here.body.water)
        } else {
            self.motion.travel.sweep(blocks, body, &step)
        };
        self.grounded = step.grounded;
        for (at, d) in self.position.iter_mut().zip(step.delta) {
            *at += d;
        }
        if !self.game_mode.takes_damage() {
            self.motion.landed();
            return;
        }
        let dy = step.delta[1];
        let sprint = self.motion.sprinting && self.life.can_sprint();
        if self.grounded {
            self.life.exhaust(movement_cost(step.delta, sprint));
        } else if was_grounded && dy > EPSILON {
            self.life.exhaust(jump_cost(sprint));
        }
        if wet {
            self.motion.landed();
            return;
        }
        if dy.abs() > EPSILON {
            self.motion.stalled = 0;
            self.motion.velocity_y = dy.clamp(-3.92, JUMP);
            self.motion.rise += dy.max(0.);
        }
        if self.life.slow_falling() {
            self.motion.fall = 0.;
        } else if dy < 0. {
            self.motion.fall -= f64::from(dy as f32);
        }
        if let Some(state) = step.support {
            if self.motion.fall > 0. {
                if let Some((height, scale)) =
                    landing(state_name(state), self.motion.fall, self.motion.shift)
                {
                    let damage = fall_damage(height, scale);
                    if damage > 0 {
                        self.life
                            .hurt(self.game_mode, Damage::Fall, damage as f32, player);
                    }
                }
            }
            self.motion.landed();
        }
    }

    /// The vanilla client integrates its own motion. If vertical reports stop
    /// over open air, continue falling from the last accepted velocity. Look and
    /// flags-only packets cannot cancel a fall. Local corrections preserve it.
    pub(super) fn tick_gravity(&mut self, blocks: &PublishedBlocks<'_>, player: &PlayerHandle) {
        self.motion.tick_start = None;
        if !self.motion.shift && self.motion.crouching {
            self.set_shift(false, blocks);
        }
        if !self.game_mode.takes_damage() {
            return;
        }
        let Some(support) = self.sweep(blocks, [0.; 3]) else {
            return;
        };
        if support.grounded || self.in_liquid(blocks) {
            self.commit_move(support, blocks, player);
            return;
        }
        self.grounded = false;
        self.motion.stalled = self.motion.stalled.saturating_add(1);
        if self.motion.stalled <= GRAVITY_GRACE {
            return;
        }
        let dy = air_velocity(self.motion.velocity_y, self.life.slow_falling());
        let Some(step) = self.sweep(blocks, [0., dy, 0.]) else {
            return;
        };
        let stalled = self.motion.stalled;
        self.commit_move(step, blocks, player);
        if !self.grounded {
            self.motion.stalled = stalled;
        }
        if self.grounded || stalled % GRAVITY_GRACE == 1 {
            self.correct_motion(player);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::ProtocolVersion;
    use crate::protocol_26_3::gameplay_tests::player_capture;

    #[test]
    fn flight_tracks_approved_movement_and_requires_the_whole_destination_body() {
        use crate::shared::ServerState;
        use crate::world::PlayerView;
        let server = ServerState::default();
        let player = server.join("Pilot", [2; 16]);
        let mut view = PlayerView::new(12., 350., 4.).with_view_distance(3);
        player.initialize_view(&view);
        player.publish_delivery(0, &[(0, 0)].into());
        let mut context = player.context();
        context.player_loaded = true;
        let blocks = server.world().blocks();
        let fly = |ctx: &mut PlayerContext, x, y| {
            ctx.move_player(
                Movement {
                    position: Some([x, y, 4.]),
                    rotation: None,
                    flags: 1,
                },
                &blocks,
                &player,
            );
        };
        for mode in [GameMode::Creative, GameMode::Spectator] {
            context.game_mode = mode;
            fly(&mut context, 15., 352.);
            for _ in 0..20 {
                context.tick_gravity(&blocks, &player);
            }
            assert_eq!(context.position, [15., 352., 4.]);
            assert!(context.ready());
            view.follow(&context);
            assert_eq!(view.generation_chunks()[1], (1, 0));
            fly(&mut context, 15.8, 353.);
            assert_eq!(context.position, [15., 352., 4.]);
            assert!(context.pending_teleport.take().is_some());
            assert_eq!(context.terrain_epoch, 0);
            assert_eq!(context.loaded.len(), 1);
        }
        player.publish_delivery(0, &[(0, 0), (1, 0)].into());
        player.publish_context(context);
        let mut context = player.context();
        fly(&mut context, 17., 354.);
        assert_eq!(context.position, [17., 354., 4.]);
        assert!(context.ready());
        view.follow(&context);
        assert_eq!(view.chunk(), (1, 0));
        assert_eq!(view.generation_chunks()[1], (2, 0));
        assert!(server.world().generation_progress(1, 0).unwrap().is_none());
    }

    #[test]
    fn air_drag_jump_and_sprint_costs_match_java() {
        let data = &player_capture()["rules"];
        for case in data["motion"]["air"].as_array().unwrap() {
            let (start, expected): (f64, f64) = serde_json::from_value(case.clone()).unwrap();
            assert!((air_velocity(start, false) - expected).abs() < 1e-14);
        }
        for case in data["motion"]["jumps"].as_array().unwrap() {
            let (sprint, velocity, cost): (bool, f64, f32) =
                serde_json::from_value(case.clone()).unwrap();
            assert_eq!(velocity, JUMP);
            assert_eq!(jump_cost(sprint), cost);
        }
        for case in data["movement"].as_array().unwrap() {
            let (sprint, [x, z], cost): (bool, [f64; 2], f32) =
                serde_json::from_value(case.clone()).unwrap();
            assert_eq!(movement_cost([x, 0., z], sprint), cost);
        }
    }

    #[test]
    fn fall_thresholds_and_version_specific_landing_rules_match_java() {
        let data = player_capture();
        let cases = data["rules"]["falls"].as_array().unwrap();
        assert_eq!(cases.len(), 45);
        for case in cases {
            let (h, scale, damage): (f64, f32, i32) = serde_json::from_value(case.clone()).unwrap();
            assert_eq!(fall_damage(h, scale), damage);
        }
        for version in ProtocolVersion::ALL {
            let rows = data[version.minecraft()]["landings"].as_array().unwrap();
            assert_eq!(
                rows.len(),
                if version == ProtocolVersion::V26_2 {
                    40
                } else {
                    56
                }
            );
            for row in rows {
                let (name, shift, distance, expected): (String, bool, f64, Vec<f64>) =
                    serde_json::from_value(row.clone()).unwrap();
                let states = match version {
                    ProtocolVersion::V26_2 => &bcore_registry::vanilla().states,
                    ProtocolVersion::V26_3 => &bcore_registry::vanilla_26_3().states,
                };
                let id = states
                    .iter()
                    .find(|s| s.name == name && s.default)
                    .unwrap()
                    .id;
                let internal = if version == ProtocolVersion::V26_2 {
                    id
                } else {
                    bcore_registry::remap_26_3_state_to_worldgen(id).unwrap()
                };
                let actual = landing(state_name(internal), distance, shift);
                if expected.is_empty() {
                    assert_eq!(actual, None);
                    continue;
                }
                let (h, scale) = actual.unwrap();
                assert_eq!((h, scale), (expected[0], expected[1] as f32), "{name}");
                assert_eq!(fall_damage(h, scale), expected[2] as i32);
            }
        }
    }
}
