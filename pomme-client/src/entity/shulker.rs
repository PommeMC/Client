//! The client half of vanilla `Shulker`: the face it clings to, the lid its
//! synced peek amount opens and the slide after a teleport.

use glam::DVec3;

use crate::physics::aabb::Aabb;
use crate::physics::movement::{movement_area, mth_sin};
use crate::position::BlockPos;
use crate::renderer::entity_model::lerp;
use crate::util::mth_clamp;
use crate::world::block::model::Direction;

const PEEK_PER_TICK: f32 = 0.05;
const TELEPORT_STEPS: u8 = 6;

/// `Shulker.getPhysicalPeek`: how far the lid sticks out, in blocks.
pub fn physical_peek(peek: f32) -> f32 {
    0.5 - mth_sin((0.5 + peek) * std::f32::consts::PI) * 0.5
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShulkerSim {
    pub attach_face: Direction,
    /// `DATA_PEEK_ID`, in hundredths.
    pub raw_peek: i8,
    /// `currentPeekAmountO`.
    peek_o: f32,
    /// `currentPeekAmount`.
    peek: f32,
    /// `clientOldAttachPosition`.
    old_attach: Option<BlockPos>,
    /// `clientSideTeleportInterpolation`.
    teleport_steps: u8,
}

impl Default for ShulkerSim {
    fn default() -> Self {
        Self {
            attach_face: Direction::Down,
            raw_peek: 0,
            peek_o: 0.0,
            peek: 0.0,
            old_attach: None,
            teleport_steps: 0,
        }
    }
}

impl ShulkerSim {
    /// `updatePeekAmount`, then the teleport slide's countdown.
    pub fn tick(&mut self) {
        self.peek_o = self.peek;
        let target = f32::from(self.raw_peek) * 0.01;
        if self.peek > target {
            self.peek = mth_clamp(self.peek - PEEK_PER_TICK, target, 1.0);
        } else if self.peek < target {
            self.peek = mth_clamp(self.peek + PEEK_PER_TICK, 0.0, target);
        }
        if self.teleport_steps > 0 {
            self.teleport_steps -= 1;
        } else {
            self.old_attach = None;
        }
    }

    /// `setPos`'s move to another block: the lid shuts, and the shell slides
    /// over from the old one. Whether a slide began.
    pub fn change_block(&mut self, from: BlockPos, to: BlockPos) -> bool {
        self.raw_peek = 0;
        if self.old_attach == Some(to) {
            return false;
        }
        self.old_attach = Some(from);
        self.teleport_steps = TELEPORT_STEPS;
        true
    }

    /// `getRenderPosition`: the offset from `block` the slide draws it at.
    pub fn render_offset(&self, block: BlockPos, partial_tick: f32) -> DVec3 {
        let Some(old) = self.old_attach.filter(|_| self.teleport_steps > 0) else {
            return DVec3::ZERO;
        };
        let left = (f32::from(self.teleport_steps) - partial_tick) / f32::from(TELEPORT_STEPS);
        (old.corner() - block.corner()) * f64::from(left).powi(2)
    }

    /// `makeBoundingBox`: the shut shell's box stretched over the raised lid.
    pub fn bounding_box(&self, shell: Aabb) -> Aabb {
        self.stretched(shell, physical_peek(self.peek))
    }

    fn stretched(&self, shell: Aabb, by: f32) -> Aabb {
        shell.expand(self.attach_face.opposite().step() * f64::from(by))
    }

    /// `onPeekAmountChange`: the space the lid rose into this tick, and the
    /// move it gives what stands there.
    pub fn lid_push(&self, shell: Aabb) -> Option<(Aabb, DVec3)> {
        let old = physical_peek(self.peek_o);
        let push = f64::from(physical_peek(self.peek) - old);
        if push <= 0.0 {
            return None;
        }
        let direction = self.attach_face.opposite();
        Some((
            movement_area(&self.stretched(shell, old), direction, push),
            direction.step() * push,
        ))
    }

    /// `getDefaultDimensions`' height stretch, only for a shell on the floor.
    pub fn height_scale(&self) -> f32 {
        if self.attach_face == Direction::Down {
            1.0 + self.peek.max(0.0)
        } else {
            1.0
        }
    }

    /// `getClientPeekAmount`.
    pub fn peek_amount(&self, partial_tick: f32) -> f32 {
        lerp(partial_tick, self.peek_o, self.peek)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lid_eases_toward_the_synced_peek() {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
        let mut sim = ShulkerSim {
            raw_peek: 30,
            ..Default::default()
        };
        for _ in 0..5 {
            sim.tick();
        }
        assert!(close(sim.peek_amount(1.0), 0.25));
        sim.tick();
        sim.tick();
        assert!(close(sim.peek_amount(0.0), 0.3) && close(sim.peek_amount(1.0), 0.3));
        sim.raw_peek = 0;
        sim.tick();
        assert!(close(sim.peek_amount(0.5), 0.275));
    }

    #[test]
    fn a_peek_above_one_hundred_never_panics() {
        let mut sim = ShulkerSim {
            raw_peek: 127,
            ..Default::default()
        };
        for _ in 0..30 {
            sim.tick();
        }
        // Vanilla's clamp lets `max` win when it is below `min`.
        sim.raw_peek = 110;
        sim.tick();
        assert!((sim.peek_amount(1.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn the_box_and_the_push_follow_the_lid() {
        let shell = Aabb::block(0, 0, 0);
        let mut sim = ShulkerSim {
            attach_face: Direction::East,
            raw_peek: 100,
            ..Default::default()
        };
        assert!(sim.lid_push(shell).is_none());
        let mut pushed = 0.0;
        for _ in 0..25 {
            sim.tick();
            if let Some((area, delta)) = sim.lid_push(shell) {
                assert!((area.max.x + pushed).abs() < 1e-5);
                pushed -= delta.x;
            }
        }
        let open = sim.bounding_box(shell);
        assert!((open.min.x + 1.0).abs() < 1e-6 && open.max == shell.max);
        assert!((pushed - 1.0).abs() < 1e-5);
        assert_eq!(sim.height_scale(), 1.0);
        sim.attach_face = Direction::Down;
        assert_eq!(sim.height_scale(), 2.0);
    }

    #[test]
    fn a_teleport_slides_in_from_the_old_block() {
        let (from, to) = (BlockPos::new(0, 0, 0), BlockPos::new(6, 0, 0));
        let mut sim = ShulkerSim::default();
        assert!(sim.change_block(from, to));
        assert_eq!(sim.render_offset(to, 0.0), DVec3::new(-6.0, 0.0, 0.0));
        for _ in 0..3 {
            sim.tick();
        }
        assert_eq!(sim.render_offset(to, 0.0), DVec3::new(-1.5, 0.0, 0.0));
        for _ in 0..3 {
            sim.tick();
        }
        assert_eq!(sim.render_offset(to, 0.0), DVec3::ZERO);
    }
}
