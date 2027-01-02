//! The client half of vanilla `Creaking`: its synced flags, the attack,
//! invulnerability and death animation clocks, and the eye flicker while it
//! tears down.

use glam::IVec3;

/// `EntityEvent.START_ATTACKING`: the attack animation.
pub const EVENT_ATTACK: i8 = 4;
/// `EntityEvent.CREAKING_HIT`: the invulnerability shudder.
pub const EVENT_INVULNERABLE_HIT: i8 = 66;

/// `ATTACK_ANIMATION_DURATION`.
const ATTACK_ANIMATION_DURATION: i32 = 15;
/// `INVULNERABILITY_ANIMATION_DURATION`.
const INVULNERABILITY_ANIMATION_DURATION: i32 = 8;

/// `Creaking`'s client state.
#[derive(Clone, Copy)]
pub struct CreakingSim {
    can_move: bool,
    active: bool,
    tearing_down: bool,
    home_pos: Option<IVec3>,
    attack_remaining: i32,
    invulnerability_remaining: i32,
    attack_start: Option<u32>,
    invulnerability_start: Option<u32>,
    death_start: Option<u32>,
    eyes_glowing: bool,
    next_flicker_time: u32,
}

impl Default for CreakingSim {
    /// `defineSynchedData`'s defaults: `CAN_MOVE` starts true.
    fn default() -> Self {
        Self {
            can_move: true,
            active: false,
            tearing_down: false,
            home_pos: None,
            attack_remaining: 0,
            invulnerability_remaining: 0,
            attack_start: None,
            invulnerability_start: None,
            death_start: None,
            eyes_glowing: false,
            next_flicker_time: 0,
        }
    }
}

/// `AnimationState.animateWhen`.
fn animate_when(state: &mut Option<u32>, condition: bool, tick_count: u32) {
    if !condition {
        *state = None;
    } else if state.is_none() {
        *state = Some(tick_count);
    }
}

impl CreakingSim {
    /// `CAN_MOVE` (data 16, boolean).
    pub fn set_can_move(&mut self, v: bool) {
        self.can_move = v;
    }

    /// `IS_ACTIVE` (data 17, boolean).
    pub fn set_active(&mut self, v: bool) {
        self.active = v;
    }

    /// `IS_TEARING_DOWN` (data 18, boolean).
    pub fn set_tearing_down(&mut self, v: bool) {
        self.tearing_down = v;
    }

    /// `HOME_POS` (data 19, optional block pos).
    pub fn set_home_pos(&mut self, pos: Option<IVec3>) {
        self.home_pos = pos;
    }

    /// `handleEntityEvent`: returns false for ids it passes on to
    /// `LivingEntity`. Event 66 then plays `hurt_sound()` and event 4
    /// `entity.creaking.attack`, both through `makeSound`.
    pub fn handle_entity_event(&mut self, id: i8) -> bool {
        match id {
            EVENT_INVULNERABLE_HIT => {
                self.invulnerability_remaining = INVULNERABILITY_ANIMATION_DURATION;
                true
            }
            EVENT_ATTACK => {
                self.attack_remaining = ATTACK_ANIMATION_DURATION;
                true
            }
            _ => false,
        }
    }

    /// The client side of `tick` once `super.tick()` has run: `aiStep`'s
    /// counters count down, then `setupAnimationStates` and `checkEyeBlink`.
    /// `tick_count` and `death_time` are the entity's after this tick's
    /// increments.
    pub fn tick(&mut self, tick_count: u32, death_time: u32) {
        if self.invulnerability_remaining > 0 {
            self.invulnerability_remaining -= 1;
        }
        if self.attack_remaining > 0 {
            self.attack_remaining -= 1;
        }
        animate_when(
            &mut self.attack_start,
            self.attack_remaining > 0,
            tick_count,
        );
        animate_when(
            &mut self.invulnerability_start,
            self.invulnerability_remaining > 0,
            tick_count,
        );
        animate_when(&mut self.death_start, self.tearing_down, tick_count);
        self.check_eye_blink(death_time);
    }

    /// `checkEyeBlink`: while it dies the eyes flicker, staying lit 2 to 8
    /// ticks and dark for longer the longer it has been dying.
    fn check_eye_blink(&mut self, death_time: u32) {
        if death_time > self.next_flicker_time {
            let (min, max) = if self.eyes_glowing {
                (2, 8)
            } else {
                (death_time / 4, death_time / 2)
            };
            self.next_flicker_time = death_time + fastrand::u32(min..=max);
            self.eyes_glowing = !self.eyes_glowing;
        }
    }

    /// `canMove`.
    pub fn can_move(&self) -> bool {
        self.can_move
    }

    /// `isHeartBound`: it has a home creaking heart.
    pub fn is_heart_bound(&self) -> bool {
        self.home_pos.is_some()
    }

    /// `getHurtSound`: a heart-bound creaking sways instead of the hostile
    /// hurt sound.
    pub fn hurt_sound(&self) -> &'static str {
        if self.is_heart_bound() {
            "entity.creaking.sway"
        } else {
            "entity.hostile.hurt"
        }
    }

    /// `CreakingRenderer.extractRenderState`'s `eyesGlowing`: the flicker
    /// while tearing down, else whether it's active.
    pub fn eyes_glowing(&self) -> bool {
        if self.tearing_down {
            self.eyes_glowing
        } else {
            self.active
        }
    }

    /// `CreakingRenderer.extractRenderState`'s overrides: while tearing down
    /// the renderer sees `deathTime = 0` and no red overlay, so it neither
    /// tips over nor flashes red.
    pub fn render_death_time(&self, death_time: f32) -> f32 {
        if self.tearing_down { 0.0 } else { death_time }
    }

    /// `hasRedOverlay` after the tearing-down override.
    pub fn render_red_overlay(&self, red_overlay: bool) -> bool {
        red_overlay && !self.tearing_down
    }

    /// `attackAnimationState`'s start tick, `None` while stopped.
    pub fn attack_start(&self) -> Option<u32> {
        self.attack_start
    }

    /// `invulnerabilityAnimationState`'s start tick.
    pub fn invulnerability_start(&self) -> Option<u32> {
        self.invulnerability_start
    }

    /// `deathAnimationState`'s start tick.
    pub fn death_start(&self) -> Option<u32> {
        self.death_start
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Event 4 plays the attack for the 14 ticks its counter stays above 0
    /// after the next tick's countdown; event 66 the shudder for 7.
    #[test]
    fn events_start_and_stop_their_animations() {
        let mut sim = CreakingSim::default();
        assert!(sim.handle_entity_event(EVENT_ATTACK));
        assert!(sim.handle_entity_event(EVENT_INVULNERABLE_HIT));
        assert!(!sim.handle_entity_event(3));
        sim.tick(10, 0);
        assert_eq!(sim.attack_start(), Some(10));
        assert_eq!(sim.invulnerability_start(), Some(10));
        for t in 11..17 {
            sim.tick(t, 0);
        }
        assert_eq!(sim.invulnerability_start(), Some(10));
        sim.tick(17, 0);
        assert_eq!(sim.invulnerability_start(), None);
        for t in 18..24 {
            sim.tick(t, 0);
        }
        assert_eq!(sim.attack_start(), Some(10));
        sim.tick(24, 0);
        assert_eq!(sim.attack_start(), None);
    }

    /// The synced data defaults to a mobile, inactive, standing creaking.
    #[test]
    fn synced_data_defaults_and_updates() {
        let mut sim = CreakingSim::default();
        assert!(sim.can_move() && !sim.active && !sim.tearing_down);
        assert!(!sim.is_heart_bound());
        assert_eq!(sim.hurt_sound(), "entity.hostile.hurt");
        sim.set_can_move(false);
        sim.set_active(true);
        sim.set_home_pos(Some(IVec3::new(1, 2, 3)));
        assert!(!sim.can_move() && sim.active && sim.is_heart_bound());
        assert_eq!(sim.hurt_sound(), "entity.creaking.sway");
    }

    /// Standing, the eyes glow while active; tearing down, they flicker on
    /// their own and the death animation runs with no tip-over or red flash.
    #[test]
    fn eyes_and_death_while_tearing_down() {
        let mut sim = CreakingSim::default();
        sim.set_active(true);
        assert!(sim.eyes_glowing());
        assert_eq!(sim.render_death_time(3.0), 3.0);
        assert!(sim.render_red_overlay(true));

        sim.set_tearing_down(true);
        sim.tick(50, 0);
        assert_eq!(sim.death_start(), Some(50));
        assert!(!sim.eyes_glowing());
        assert_eq!(sim.render_death_time(3.0), 0.0);
        assert!(!sim.render_red_overlay(true));

        sim.tick(51, 1);
        assert!(sim.eyes_glowing());
        assert_eq!(sim.next_flicker_time, 1);
        let mut flips = 0;
        let mut lit = sim.eyes_glowing();
        for d in 2..45 {
            sim.tick(50 + d, d);
            if sim.eyes_glowing() != lit {
                flips += 1;
                lit = sim.eyes_glowing();
            }
        }
        assert!(flips >= 2);
        assert_eq!(sim.death_start(), Some(50));
    }
}
