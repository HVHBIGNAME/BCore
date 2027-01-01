//! Motion over the same published static shapes used for player movement.
use super::{collision, damage::Path, BlockPos, Drop, Position};
use crate::blocks::contact::{flow, Fluid};
use crate::chunk_store::ChunkStoreVersion;

const GRAVITY: f64 = 0.04;
const DRAG: f32 = 0.98;
const FLOAT_HEIGHT: f64 = 0.1_f32 as f64;

/// Indexed once at collision catalog initialization, in internal state order.
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub(in crate::blocks) enum ItemSurface {
    #[default]
    Ordinary,
    Ice,
    BlueIce,
    Slime,
    Spring,
    Slow,
    Water,
}

impl ItemSurface {
    pub(in crate::blocks) fn from_name(name: &str) -> Self {
        match name {
            "minecraft:ice" | "minecraft:frosted_ice" | "minecraft:packed_ice" => Self::Ice,
            "minecraft:blue_ice" => Self::BlueIce,
            "minecraft:slime_block" => Self::Slime,
            "minecraft:shelf_mushroom" => Self::Spring,
            "minecraft:straw_bed" => Self::Ordinary,
            s if s.ends_with("_bed") => Self::Spring,
            "minecraft:soul_sand" | "minecraft:honey_block" => Self::Slow,
            "minecraft:water" | "minecraft:bubble_column" => Self::Water,
            _ => Self::Ordinary,
        }
    }

    fn friction(self) -> f32 {
        match self {
            Self::Ice => 0.98,
            Self::BlueIce => 0.989,
            Self::Slime => 0.8,
            _ => 0.6,
        }
    }

    fn bounce(self) -> f64 {
        match self {
            Self::Slime => f64::from(0.8_f32),
            Self::Spring => f64::from(0.6_f32),
            _ => 0.,
        }
    }

    fn speed(self) -> f64 {
        if self == Self::Slow {
            f64::from(0.4_f32)
        } else {
            1.
        }
    }

    fn rebound(self, version: ChunkStoreVersion, desired: f64, clipped: f64) -> f64 {
        // At exactly one gravity step 776 still rebounds; 777 comes to rest.
        if desired > -GRAVITY || desired == -GRAVITY && version == ChunkStoreVersion::V26_3 {
            return 0.;
        }
        let fraction = clipped / desired;
        let impact = (GRAVITY * fraction - desired) * (1. - (1. - f64::from(DRAG)) * fraction);
        impact * self.bounce()
    }
}

fn float(mut v: [f64; 3], kind: Fluid) -> [f64; 3] {
    let drag = f64::from(match kind {
        Fluid::Water => 0.99_f32,
        Fluid::Lava => 0.95_f32,
    });
    v[0] *= drag;
    v[2] *= drag;
    if v[1] < 0.06 {
        v[1] += f64::from(0.0005_f32);
    }
    v
}

pub(super) fn cell(p: Position) -> BlockPos {
    BlockPos::new(p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32)
}

impl Drop {
    /// Pickup delay is decremented before merging. Age advances afterwards.
    pub(super) fn advance(
        &mut self,
        version: ChunkStoreVersion,
        block: impl Fn(BlockPos) -> Option<u32>,
    ) -> bool {
        let start = cell(self.entity.position);
        self.ticks = self.ticks.wrapping_add(1);
        self.delay = self.delay.saturating_sub(1);
        // An unavailable column defers the displacement as a whole.
        if self.tick_motion(version, &block).is_none() {
            return false;
        }
        self.check_contacts(version, &block);
        // The second impulse samples the destination after collision and drag.
        if let Some(fluid) = flow::sample(self.body(), version, &block) {
            self.motion = fluid.push_item(self.motion);
            if fluid.depth[0] > 0. {
                self.fall = 0.;
            }
        }
        let interval = if cell(self.entity.position) == start {
            40
        } else {
            2
        };
        self.ticks.is_multiple_of(interval) && self.can_merge()
    }

    fn tick_motion(
        &mut self,
        version: ChunkStoreVersion,
        block: impl Fn(BlockPos) -> Option<u32>,
    ) -> Option<()> {
        let fluid = flow::sample(self.body(), version, &block);
        self.base_tick(fluid.as_ref().is_some_and(|f| f.depth[1] > 0.));
        let fluid = fluid?;
        let [water, lava] = fluid.depth;
        let velocity = fluid.push_item(self.motion);
        let mut v = if water > FLOAT_HEIGHT {
            float(velocity, Fluid::Water)
        } else if lava > FLOAT_HEIGHT {
            float(velocity, Fluid::Lava)
        } else {
            let mut v = velocity;
            v[1] -= GRAVITY;
            v
        };
        let surface = |state| {
            collision::cell(version, state)
                .expect("published state")
                .item_surface
        };
        let at = |p| block(p).map(surface).unwrap_or_default();
        let moving = !self.grounded
            || v[0] * v[0] + v[2] * v[2] > f64::from(1.0e-5f32)
            || self
                .ticks
                .wrapping_add(self.entity.id as u32)
                .is_multiple_of(4);
        let mut support = ItemSurface::Ordinary;
        let mut horizontal = 1.;
        if moving {
            let mut desired = v;
            if self.snow_drag {
                desired[0] *= f64::from(0.9f32);
                desired[1] *= 1.5;
                desired[2] *= f64::from(0.9f32);
            }
            let step = collision::sweep(version, &block, self.body(), desired)?;
            self.last_move = Some(Path {
                start: self.entity.position,
                order: step.order,
            });
            if self.snow_drag {
                v = [0.; 3];
                self.snow_drag = false;
            }
            let [dx, dy, dz] = step.delta;
            let p = &mut self.entity.position;
            let moved = dx * dx + dy * dy + dz * dz;
            if moved > 1.0e-7 || desired.iter().map(|x| x * x).sum::<f64>() - moved < 1.0e-7 {
                p.x = (p.x + dx).clamp(-30_000_000., 30_000_000.);
                p.y = (p.y + dy).min(20_000_000.);
                p.z = (p.z + dz).clamp(-30_000_000., 30_000_000.);
            }
            self.grounded = desired[1] < 0. && desired[1] != dy;
            if self.grounded || water > 0. {
                self.fall = 0.;
            } else if dy < 0. {
                self.fall -= f64::from(dy as f32);
            }
            support = step.support.map(surface).unwrap_or_default();
            // A lethal base tick skips the entity's collision response. The
            // item tick still applies drag and the final ground rebound.
            let speed = if self.condition.health <= 0 {
                1.
            } else {
                if desired[1] != dy {
                    v[1] = support.rebound(version, v[1], dy);
                }
                for i in [0, 2] {
                    if (desired[i] - step.delta[i]).abs() > 1.0e-5 {
                        v[i] = 0.;
                    }
                }
                let pos = cell(*p);
                match at(pos) {
                    ItemSurface::Water => 1.,
                    ItemSurface::Slow => ItemSurface::Slow.speed(),
                    _ => at(pos - BlockPos::new(0, 1, 0)).speed(),
                }
            };
            let drag = if self.grounded {
                DRAG * support.friction()
            } else {
                DRAG
            };
            horizontal = speed * f64::from(drag);
        } else if self.grounded {
            let p = self.entity.position;
            support = at(cell(Position {
                y: p.y - 1.0e-5,
                ..p
            }));
        }
        // Slime also slows a resting item on ticks without a movement sweep.
        if self.grounded && support == ItemSurface::Slime && v[1].abs() < 0.1 {
            horizontal *= 0.4 + v[1].abs() * 0.2;
        }
        v[0] *= horizontal;
        v[2] *= horizontal;
        if moving {
            v[1] *= f64::from(DRAG);
            if self.grounded && v[1] < 0. {
                v[1] *= -0.5;
            }
        }
        self.motion = v;
        Some(())
    }
}

#[cfg(test)]
mod tests;
