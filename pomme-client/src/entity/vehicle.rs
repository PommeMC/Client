//! `VehicleEntity`'s synched hurt state, which boats and minecarts share.

use super::MetaValue;

/// `AbstractBoat.animateHurt` and `AbstractMinecart.animateHurt`'s hurt time.
pub const HURT_TIME: i32 = 10;

/// `VehicleEntity.DATA_ID_HURT`, `DATA_ID_HURTDIR` and `DATA_ID_DAMAGE`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VehicleHurt {
    pub time: i32,
    pub dir: i32,
    pub damage: f32,
}

impl Default for VehicleHurt {
    /// `VehicleEntity.defineSynchedData`.
    fn default() -> Self {
        Self {
            time: 0,
            dir: 1,
            damage: 0.0,
        }
    }
}

impl VehicleHurt {
    /// The synched value at `index`; whether it was one of them.
    pub fn apply_data(&mut self, index: u8, value: &MetaValue) -> bool {
        match (index, value) {
            (8, MetaValue::Int(time)) => self.time = *time,
            (9, MetaValue::Int(dir)) => self.dir = *dir,
            (10, MetaValue::Float(damage)) => self.damage = *damage,
            _ => return false,
        }
        true
    }

    /// `animateHurt`: the client's own wobble on a hit.
    pub fn animate(&mut self) {
        self.dir = -self.dir;
        self.time = HURT_TIME;
        self.damage += self.damage * 10.0;
    }

    /// The countdowns at the head of the vehicle's `tick`.
    pub fn tick(&mut self) {
        if self.time > 0 {
            self.time -= 1;
        }
        if self.damage > 0.0 {
            self.damage -= 1.0;
        }
    }

    /// The renderers' wobble about X, in degrees, at `partial`.
    pub fn wobble_degrees(&self, partial: f32) -> f32 {
        let time = self.time as f32 - partial;
        if time <= 0.0 {
            return 0.0;
        }
        let damage = (self.damage - partial).max(0.0);
        time.sin() * time * damage / 10.0 * self.dir as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hit flips the side, restarts the wobble and grows the damage
    /// elevenfold; ticks count both down.
    #[test]
    fn a_hit_wobbles_and_ticks_down() {
        let mut hurt = VehicleHurt {
            damage: 2.0,
            ..Default::default()
        };
        hurt.animate();
        assert_eq!((hurt.time, hurt.dir, hurt.damage), (HURT_TIME, -1, 22.0));
        hurt.tick();
        assert_eq!((hurt.time, hurt.damage), (HURT_TIME - 1, 21.0));
        assert_eq!(VehicleHurt::default().wobble_degrees(0.0), 0.0);
    }
}
