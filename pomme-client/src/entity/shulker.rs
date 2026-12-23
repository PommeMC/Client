//! The client half of vanilla `Shulker`: the face it clings to and the lid
//! its synced peek amount opens.

use crate::util::mth_clamp;
use crate::world::block::model::Direction;

/// `Shulker.updatePeekAmount`'s step a tick.
const PEEK_STEP: f32 = 0.05;

/// `Shulker`'s client state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShulkerSim {
    /// `DATA_ATTACH_FACE_ID`.
    attach_face: Direction,
    /// `DATA_PEEK_ID`, in hundredths.
    raw_peek: u8,
    /// `currentPeekAmountO`.
    peek_o: f32,
    /// `currentPeekAmount`.
    peek: f32,
}

impl Default for ShulkerSim {
    fn default() -> Self {
        Self {
            attach_face: Direction::Down,
            raw_peek: 0,
            peek_o: 0.0,
            peek: 0.0,
        }
    }
}

impl ShulkerSim {
    pub fn set_attach_face(&mut self, face: Direction) {
        self.attach_face = face;
    }

    pub fn set_raw_peek(&mut self, peek: u8) {
        self.raw_peek = peek;
    }

    pub fn attach_face(&self) -> Direction {
        self.attach_face
    }

    /// `updatePeekAmount`: the lid moves toward the synced amount by
    /// [`PEEK_STEP`] a tick.
    pub fn tick(&mut self) {
        self.peek_o = self.peek;
        let target = f32::from(self.raw_peek) * 0.01;
        if self.peek > target {
            self.peek = mth_clamp(self.peek - PEEK_STEP, target, 1.0);
        } else if self.peek < target {
            self.peek = mth_clamp(self.peek + PEEK_STEP, 0.0, target);
        }
    }

    /// `getClientPeekAmount`.
    pub fn peek_amount(&self, partial_tick: f32) -> f32 {
        self.peek_o + (self.peek - self.peek_o) * partial_tick
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lid_eases_toward_the_synced_peek() {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
        let mut sim = ShulkerSim::default();
        sim.set_raw_peek(30);
        for _ in 0..5 {
            sim.tick();
        }
        assert!(close(sim.peek_amount(1.0), 0.25));
        sim.tick();
        sim.tick();
        assert!(close(sim.peek_amount(0.0), 0.3) && close(sim.peek_amount(1.0), 0.3));
        sim.set_raw_peek(0);
        sim.tick();
        assert!(close(sim.peek_amount(0.5), 0.275));
    }

    #[test]
    fn a_peek_above_one_hundred_never_panics() {
        let mut sim = ShulkerSim::default();
        sim.set_raw_peek(255);
        for _ in 0..60 {
            sim.tick();
        }
        // Vanilla's clamp lets `max` win when it is below `min`.
        sim.set_raw_peek(150);
        sim.tick();
        assert!((sim.peek_amount(1.0) - 1.0).abs() < 1e-6);
    }
}
