//! Each chest state has at most one connection, perpendicular to its facing.
use bcore_core::BlockPos;
use bcore_registry::block_state;

use crate::block_entity::ChestKind;
use crate::block_predicate::{catalog, Direction};

#[derive(Debug, Clone, Copy)]
pub struct ChestPlacement {
    pub kind: ChestKind,
    pub yaw: f32,
    pub face: Direction,
    pub secondary: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum ChestEdit {
    Place(ChestPlacement),
    Break,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ChestState {
    pub kind: ChestKind,
    pub facing: Direction,
    pub partner: Option<Direction>,
    pub wet: bool,
}

pub(super) fn relative(p: BlockPos, dir: Direction) -> Option<BlockPos> {
    let (x, y, z) = dir.step((0, 0, 0));
    Some(BlockPos::new(
        p.x.checked_add(x)?,
        p.y.checked_add(y)?,
        p.z.checked_add(z)?,
    ))
}

fn clockwise(facing: Direction) -> Direction {
    match facing {
        Direction::North => Direction::East,
        Direction::East => Direction::South,
        Direction::South => Direction::West,
        Direction::West => Direction::North,
        _ => unreachable!("horizontal chest facing"),
    }
}

impl ChestState {
    pub fn read(id: u32) -> Option<Self> {
        let kind = ChestKind::from_state(id)?;
        let props = &bcore_registry::vanilla().states[id as usize].properties;
        let facing = match props["facing"].as_str() {
            "north" => Direction::North,
            "east" => Direction::East,
            "south" => Direction::South,
            "west" => Direction::West,
            _ => return None,
        };
        let partner = match props["type"].as_str() {
            "single" => None,
            "left" => Some(clockwise(facing)),
            "right" => Some(clockwise(facing).opposite()),
            _ => return None,
        };
        Some(Self {
            kind,
            facing,
            partner,
            wet: props["waterlogged"] == "true",
        })
    }

    pub fn left(self) -> bool {
        self.partner == Some(clockwise(self.facing))
    }

    pub fn id(self) -> u32 {
        let facing = match self.facing {
            Direction::North => "north",
            Direction::East => "east",
            Direction::South => "south",
            Direction::West => "west",
            _ => unreachable!("horizontal chest facing"),
        };
        let side = if self.partner.is_none() {
            "single"
        } else if self.left() {
            "left"
        } else {
            "right"
        };
        let def = catalog()
            .definition(self.kind.id())
            .expect("chest definition");
        let state = def
            .with_property(def.default_state, "facing", facing)
            .expect("facing");
        let state = def.with_property(state, "type", side).expect("chest type");
        def.with_property(
            state,
            "waterlogged",
            if self.wet { "true" } else { "false" },
        )
        .expect("waterlogged")
    }

    pub fn replacement(self) -> u32 {
        if self.wet {
            block_state::WATER
        } else {
            block_state::AIR
        }
    }

    /// A different block at the connected face splits the pair. Another state
    /// of the same block only invites an unpaired chest to connect.
    pub fn updated(mut self, face: Direction, neighbor: Option<Self>) -> Self {
        match neighbor.filter(|n| n.kind == self.kind) {
            Some(n)
                if self.partner.is_none()
                    && n.facing == self.facing
                    && n.partner == Some(face.opposite()) =>
            {
                self.partner = Some(face)
            }
            None if self.partner == Some(face) => self.partner = None,
            _ => {}
        }
        self
    }
}

impl ChestPlacement {
    pub(super) fn resolve(
        self,
        target: u32,
        block: impl Fn(Direction) -> Option<u32>,
    ) -> Option<ChestState> {
        if !self.yaw.is_finite()
            || !(crate::is_air(target)
                || matches!(
                    bcore_registry::block_state_name(target),
                    Some("minecraft:water" | "minecraft:lava")
                ))
        {
            return None;
        }
        // Facing is opposite the player's direction. Keep the half turn at
        // negative yaw boundaries on the same side as Direction.fromYRot.
        let turn = (f64::from(self.yaw) / 90. + 0.5).floor() as i32;
        let facing = Direction::HORIZONTAL[(turn & 3) as usize];
        let mut result = ChestState {
            kind: self.kind,
            facing,
            partner: None,
            wet: target == block_state::WATER,
        };
        let single =
            |id| ChestState::read(id).filter(|n| n.kind == self.kind && n.partner.is_none());
        if self.secondary {
            let dir = self.face.opposite();
            if Direction::HORIZONTAL.contains(&dir) {
                if let Some(other) = single(block(dir)?) {
                    if other.facing != dir && other.facing != dir.opposite() {
                        result.facing = other.facing;
                        result.partner = Some(dir);
                    }
                }
            }
        } else {
            let right = clockwise(facing);
            for dir in [right, right.opposite()] {
                if single(block(dir)?).is_some_and(|n| n.facing == facing) {
                    result.partner = Some(dir);
                    break;
                }
            }
        }
        Some(result)
    }
}
