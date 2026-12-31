//! Level and total points are independent in Java commands. Setting a level
//! keeps fractional progress and does not award the corresponding total XP.
use super::wire;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct Experience {
    pub level: i32,
    pub progress: f32,
    pub total: i32,
}

impl Experience {
    pub fn needed(&self) -> i32 {
        match self.level {
            l @ 0..=14 => 7 + l * 2,
            l @ 15..=29 => 37 + (l - 15) * 5,
            l => 112 + (l - 30) * 9,
        }
    }

    pub fn points(&self) -> i32 {
        (self.progress * self.needed() as f32).floor() as i32
    }

    pub fn set_points(&mut self, points: i32) -> bool {
        if !(0..self.needed()).contains(&points) {
            return false;
        }
        self.progress = points as f32 / self.needed() as f32;
        true
    }

    pub fn add_levels(&mut self, change: i32) -> bool {
        let level = self.level.saturating_add(change);
        if level < 0 {
            *self = Self::default();
        } else if level > 1_000_000 {
            return false;
        } else {
            self.level = level;
        }
        true
    }

    pub fn add_points(&mut self, change: i32) -> bool {
        let mut next = *self;
        next.progress += change as f32 / next.needed() as f32;
        next.total = next.total.saturating_add(change).max(0);
        while next.progress < 0. {
            let deficit = next.progress * next.needed() as f32;
            if next.level == 0 {
                next = Self::default();
                break;
            }
            next.level -= 1;
            next.progress = 1. + deficit / next.needed() as f32;
        }
        while next.progress >= 1. {
            let leftover = (next.progress - 1.) * next.needed() as f32;
            if !next.add_levels(1) {
                return false;
            }
            next.progress = leftover / next.needed() as f32;
        }
        *self = next;
        true
    }

    pub fn packet(&self) -> Vec<u8> {
        wire::xp(self.progress, self.level, self.total)
    }
}
