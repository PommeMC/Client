//! The client half of vanilla `Guardian`: the tail and spike animations its
//! `aiStep` runs, and the attack beam's charge.

use glam::DVec3;
use pomme_registry::builtin::EntityKind;

/// `Guardian`'s and `ElderGuardian`'s client state.
#[derive(Clone, Copy)]
pub struct GuardianSim {
    /// `DATA_ID_MOVING`.
    pub moving: bool,
    /// `DATA_ID_ATTACK_TARGET`: the id it fires its beam at, 0 for none.
    pub attack_target: i32,
    tail: f32,
    prev_tail: f32,
    tail_speed: f32,
    spikes: f32,
    prev_spikes: f32,
    attack_time: i32,
    touched_ground: bool,
}

impl Default for GuardianSim {
    fn default() -> Self {
        let tail = fastrand::f32();
        Self {
            moving: false,
            attack_target: 0,
            tail,
            prev_tail: tail,
            tail_speed: 0.0,
            spikes: 0.0,
            prev_spikes: 0.0,
            attack_time: 0,
            touched_ground: false,
        }
    }
}

/// `Guardian.getAttackDuration`: the elder charges its beam faster.
fn attack_duration(kind: EntityKind) -> i32 {
    if kind == EntityKind::ElderGuardian {
        60
    } else {
        80
    }
}

impl GuardianSim {
    /// `onSyncedDataUpdated`'s attack target: a new one restarts the charge.
    pub fn set_attack_target(&mut self, id: i32) {
        self.attack_target = id;
        self.attack_time = 0;
    }

    /// The client side of `aiStep` for a living guardian moving `velocity`,
    /// standing over a block it can stand on or not: returns whether it
    /// flops on land.
    // TODO: the `BUBBLE` trail and beam particles (no bubble particle yet),
    // and the look control turning the head to the target.
    pub fn tick(
        &mut self,
        kind: EntityKind,
        in_water: bool,
        velocity: DVec3,
        silent: bool,
        can_stand_below: bool,
    ) -> bool {
        let mut flops = false;
        self.prev_tail = self.tail;
        if !in_water {
            self.tail_speed = 2.0;
            flops = velocity.y > 0.0 && self.touched_ground && !silent;
            self.touched_ground = velocity.y < 0.0 && can_stand_below;
        } else if self.moving {
            self.tail_speed = if self.tail_speed < 0.5 {
                4.0
            } else {
                self.tail_speed + (0.5 - self.tail_speed) * 0.1
            };
        } else {
            self.tail_speed += (0.125 - self.tail_speed) * 0.2;
        }
        self.tail += self.tail_speed;
        self.prev_spikes = self.spikes;
        self.spikes = if !in_water {
            fastrand::f32()
        } else if self.moving {
            self.spikes + (0.0 - self.spikes) * 0.25
        } else {
            self.spikes + (1.0 - self.spikes) * 0.06
        };
        if self.attack_target != 0 && self.attack_time < attack_duration(kind) {
            self.attack_time += 1;
        }
        flops
    }

    /// `getTailAnimation`.
    pub fn tail(&self, partial: f32) -> f32 {
        self.prev_tail + (self.tail - self.prev_tail) * partial
    }

    /// `getSpikesAnimation`.
    pub fn spikes(&self, partial: f32) -> f32 {
        self.prev_spikes + (self.spikes - self.prev_spikes) * partial
    }

    /// `getAttackAnimationScale`.
    pub fn attack_scale(&self, kind: EntityKind, partial: f32) -> f32 {
        (self.attack_time as f32 + partial) / attack_duration(kind) as f32
    }

    /// `getClientSideAttackTime` plus `partial`.
    pub fn attack_time(&self, partial: f32) -> f32 {
        self.attack_time as f32 + partial
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In still water the spikes ease out and the tail slows; moving pulls
    /// them in and kicks the tail.
    #[test]
    fn water_eases_the_spikes_and_tail() {
        let mut sim = GuardianSim::default();
        sim.tick(EntityKind::Guardian, true, DVec3::ZERO, false, false);
        assert!((sim.spikes - 0.06).abs() < 1e-6);
        sim.moving = true;
        sim.tick(EntityKind::Guardian, true, DVec3::ZERO, false, false);
        assert_eq!(sim.tail_speed, 4.0);
        assert!(sim.spikes < 0.06);
    }

    /// On land it flops when it rises off a block it had come down on.
    #[test]
    fn it_flops_off_the_ground() {
        let mut sim = GuardianSim::default();
        assert!(!sim.tick(EntityKind::Guardian, false, DVec3::NEG_Y, false, true));
        assert!(sim.tick(EntityKind::Guardian, false, DVec3::Y, false, true));
        assert!(!sim.tick(EntityKind::Guardian, false, DVec3::Y, false, true));
    }

    /// The beam charges up to its duration, and a new target restarts it.
    #[test]
    fn the_beam_charges_and_restarts() {
        let mut sim = GuardianSim::default();
        sim.set_attack_target(5);
        for _ in 0..100 {
            sim.tick(EntityKind::ElderGuardian, true, DVec3::ZERO, false, false);
        }
        assert_eq!(sim.attack_scale(EntityKind::ElderGuardian, 0.0), 1.0);
        sim.set_attack_target(6);
        assert_eq!(sim.attack_time(0.0), 0.0);
    }
}
