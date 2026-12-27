//! Vanilla `LivingEntity.SwingState`: the arm swing of an attack or a use.

use pomme_item::components::{SwingAnimation, SwingAnimationType};
use pomme_protocol::serverbound::InteractionHand;

use crate::mob_effect::{ActiveMobEffects, MINING_FATIGUE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Swing {
    hand: InteractionHand,
    animation: SwingAnimation,
    duration: i32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SwingState {
    current: Option<Swing>,
    ticks: i32,
    old_animation: f32,
    animation: f32,
}

impl SwingState {
    /// Vanilla `startIfAble`: restarts when idle or past the halfway point.
    pub fn start(&mut self, hand: InteractionHand, animation: SwingAnimation, duration: i32) {
        if self
            .current
            .is_some_and(|swing| self.ticks <= swing.duration / 2 && self.ticks > 0)
        {
            return;
        }
        let swing = Some(Swing {
            hand,
            animation,
            duration,
        });
        if swing != self.current {
            self.old_animation = 0.0;
            self.animation = 0.0;
        }
        self.current = swing;
        self.ticks = 0;
    }

    pub fn tick(&mut self) {
        self.old_animation = self.animation;
        let Some(swing) = self.current else {
            self.animation = 0.0;
            return;
        };
        if swing.duration > 0 {
            self.animation = (self.ticks as f32 / swing.duration as f32).min(1.0);
        }
        let ticks = self.ticks;
        self.ticks += 1;
        if ticks > swing.duration {
            self.current = None;
            self.animation = 0.0;
        }
    }

    /// Vanilla `getSwingAnimation`.
    pub fn progress(&self, partial_tick: f32) -> f32 {
        let mut diff = self.animation - self.old_animation;
        if diff < 0.0 {
            diff += 1.0;
        }
        self.old_animation + diff * partial_tick
    }

    /// The arm swing has moved off its start (vanilla `animation > 0`).
    pub fn is_animating(&self) -> bool {
        self.animation > 0.0
    }

    /// Vanilla `getCurrentSwing`'s hand and animation type.
    pub fn current(&self) -> Option<(InteractionHand, SwingAnimationType)> {
        self.current.map(|swing| (swing.hand, swing.animation.kind))
    }
}

/// Vanilla `getModifiedSwingDuration`: haste and conduit power shorten a
/// swing, mining fatigue lengthens it.
pub fn modified_duration(animation: SwingAnimation, effects: &ActiveMobEffects) -> i32 {
    if let Some(amplifier) = effects.dig_speed_amplifier() {
        animation.duration - (1 + amplifier)
    } else if let Some(amplifier) = effects.amplifier(MINING_FATIGUE) {
        animation.duration + (1 + amplifier) * 2
    } else {
        animation.duration
    }
}

/// The ticks between two kinetic hits that each get feedback.
pub const KINETIC_HIT_FEEDBACK_GAP: u32 = 10;
/// The tick count of an entity whose kinetic weapon has not landed.
pub const NO_KINETIC_HIT: u32 = u32::MAX;

/// Vanilla `LivingEntity.updateSwimAmount`.
pub fn next_swim_amount(amount: f32, visually_swimming: bool) -> f32 {
    let step = if visually_swimming { 0.09 } else { -0.09 };
    (amount + step).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HAND: InteractionHand = InteractionHand::MainHand;

    fn started(duration: i32) -> SwingState {
        let mut state = SwingState::default();
        state.start(HAND, SwingAnimation::default(), duration);
        state
    }

    #[test]
    fn a_swing_runs_to_one_and_then_ends() {
        let mut state = started(4);
        let progress: Vec<f32> = std::iter::from_fn(|| {
            state.tick();
            Some(state.animation)
        })
        .take(7)
        .collect();
        assert_eq!(progress, [0.0, 0.25, 0.5, 0.75, 1.0, 0.0, 0.0]);
        assert_eq!(state.current(), None);
    }

    #[test]
    fn a_swing_restarts_only_past_its_half() {
        let mut state = started(6);
        for _ in 0..3 {
            state.tick();
        }
        state.start(InteractionHand::OffHand, SwingAnimation::default(), 6);
        assert_eq!(state.current().map(|(hand, _)| hand), Some(HAND));
        state.tick();
        state.start(InteractionHand::OffHand, SwingAnimation::default(), 6);
        assert_eq!(
            state.current().map(|(hand, _)| hand),
            Some(InteractionHand::OffHand)
        );
    }

    #[test]
    fn progress_wraps_past_one_into_the_next_swing() {
        let state = SwingState {
            old_animation: 0.8,
            animation: 0.0,
            ..Default::default()
        };
        assert!((state.progress(0.5) - 0.9).abs() < 1e-6);
    }
}
