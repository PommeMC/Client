//! `NewMinecartBehavior`'s client side: the steps the server sends along a
//! track, and the position and rotation they lerp the cart through.

use glam::DVec3;
use pomme_protocol::entity::MinecartStep;

use super::lerp_angle;

/// The ticks a batch of steps is played over (`lerpDelay`'s reset).
const LERP_TICKS: i32 = 3;

const ZERO_STEP: MinecartStep = MinecartStep {
    position: DVec3::ZERO,
    movement: DVec3::ZERO,
    y_rot: 0.0,
    x_rot: 0.0,
    weight: 0.0,
};

/// Where `getCurrentLerpStep` puts the cart between two steps.
struct StepPartialTicks {
    partial: f32,
    current: MinecartStep,
    previous: MinecartStep,
}

/// What `lerpClientPositionAndRotation` sets on the cart.
pub struct LerpedCart {
    pub position: DVec3,
    pub movement: DVec3,
    pub x_rot: f32,
    pub y_rot: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MinecartLerp {
    steps: Vec<MinecartStep>,
    current_steps: Vec<MinecartStep>,
    current_total_weight: f64,
    delay: i32,
    old: MinecartStep,
}

impl Default for MinecartLerp {
    fn default() -> Self {
        Self {
            steps: Vec::new(),
            current_steps: Vec::new(),
            current_total_weight: 0.0,
            delay: 0,
            old: ZERO_STEP,
        }
    }
}

impl MinecartLerp {
    /// `handleMinecartAlongTrack`.
    pub fn push(&mut self, steps: &[MinecartStep]) {
        self.steps.extend_from_slice(steps);
    }

    /// `cartHasPosRotLerp`.
    pub fn has_lerp(&self) -> bool {
        !self.current_steps.is_empty()
    }

    /// `lerpClientPositionAndRotation`, from the cart's state before it.
    pub fn tick(
        &mut self,
        position: DVec3,
        movement: DVec3,
        y_rot: f32,
        x_rot: f32,
    ) -> Option<LerpedCart> {
        self.delay -= 1;
        if self.delay <= 0 {
            self.old = MinecartStep {
                position,
                movement,
                y_rot,
                x_rot,
                weight: 0.0,
            };
            self.current_steps.clear();
            if !self.steps.is_empty() {
                self.current_steps.append(&mut self.steps);
                self.current_total_weight = self
                    .current_steps
                    .iter()
                    .map(|step| f64::from(step.weight))
                    .sum();
                self.delay = if self.current_total_weight == 0.0 {
                    0
                } else {
                    LERP_TICKS
                };
            }
        }
        self.has_lerp().then(|| LerpedCart {
            position: self.position(1.0),
            movement: self.movement(1.0),
            x_rot: self.x_rot(1.0),
            y_rot: self.y_rot(1.0),
        })
    }

    pub fn position(&self, partial_tick: f32) -> DVec3 {
        let step = self.step_at(partial_tick);
        step.previous
            .position
            .lerp(step.current.position, f64::from(step.partial))
    }

    pub fn movement(&self, partial_tick: f32) -> DVec3 {
        let step = self.step_at(partial_tick);
        step.previous
            .movement
            .lerp(step.current.movement, f64::from(step.partial))
    }

    pub fn x_rot(&self, partial_tick: f32) -> f32 {
        let step = self.step_at(partial_tick);
        lerp_angle(step.previous.x_rot, step.current.x_rot, step.partial)
    }

    pub fn y_rot(&self, partial_tick: f32) -> f32 {
        let step = self.step_at(partial_tick);
        lerp_angle(step.previous.y_rot, step.current.y_rot, step.partial)
    }

    /// `getCurrentLerpStep`.
    fn step_at(&self, partial_tick: f32) -> StepPartialTicks {
        let alpha = (LERP_TICKS - self.delay) as f32 + partial_tick;
        let alpha = alpha / LERP_TICKS as f32;
        let mut count_up = 0.0_f32;
        let mut partial = 1.0_f32;
        let mut found = None;
        for (index, step) in self.current_steps.iter().enumerate() {
            if step.weight <= 0.0 {
                continue;
            }
            count_up += step.weight;
            if f64::from(count_up) >= self.current_total_weight * f64::from(alpha) {
                let before = count_up - step.weight;
                partial = ((f64::from(alpha) * self.current_total_weight - f64::from(before))
                    / f64::from(step.weight)) as f32;
                found = Some(index);
                break;
            }
        }
        let index = found.unwrap_or(self.current_steps.len().saturating_sub(1));
        StepPartialTicks {
            partial,
            current: self.current_steps.get(index).copied().unwrap_or(ZERO_STEP),
            previous: index
                .checked_sub(1)
                .and_then(|previous| self.current_steps.get(previous))
                .copied()
                .unwrap_or(self.old),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(x: f64, weight: f32) -> MinecartStep {
        MinecartStep {
            position: DVec3::new(x, 0.0, 0.0),
            movement: DVec3::ZERO,
            y_rot: 0.0,
            x_rot: 0.0,
            weight,
        }
    }

    #[test]
    fn a_batch_is_played_over_three_ticks_by_weight() {
        let mut lerp = MinecartLerp::default();
        lerp.push(&[step(1.0, 1.0), step(3.0, 3.0)]);
        let mut x = || {
            lerp.tick(DVec3::ZERO, DVec3::ZERO, 0.0, 0.0)
                .map(|cart| cart.position.x)
                .unwrap()
        };
        for expected in [1.0 + 2.0 / 9.0, 1.0 + 2.0 * 5.0 / 9.0, 3.0] {
            let at = x();
            assert!((at - expected).abs() < 1e-6, "{at} != {expected}");
        }
    }

    #[test]
    fn nothing_lerps_without_steps() {
        let mut lerp = MinecartLerp::default();
        assert!(lerp.tick(DVec3::ZERO, DVec3::ZERO, 0.0, 0.0).is_none());
        assert!(!lerp.has_lerp());
    }
}
