//! Vanilla `BrushItem`, and the sounds a `BrushableBlock` gives it.

use glam::DVec3;

use crate::world::block::model::Direction;

/// `BrushItem.USE_DURATION`.
pub const USE_DURATION: i32 = 200;
/// `BrushItem.ANIMATION_DURATION`: one swipe.
pub const ANIMATION_DURATION: i32 = 10;
const GENERIC_SOUND: &str = "item.brush.brushing.generic";

// TODO: `BrushableBlock.animateTick`, the falling dust under a suspicious
// block with air below it (no block animateTick or FallingDustParticle yet).
/// `BrushableBlock.brushSound`, which `Blocks` also gives both suspicious
/// blocks as their `brushCompletedSound`.
pub fn brushable_sound(block_id: &str) -> Option<&'static str> {
    match block_id {
        "suspicious_sand" => Some("item.brush.brushing.sand"),
        "suspicious_gravel" => Some("item.brush.brushing.gravel"),
        _ => None,
    }
}

/// `onUseTick`'s sound for brushing `block_id`.
pub fn brush_sound(block_id: &str) -> &'static str {
    brushable_sound(block_id).unwrap_or(GENERIC_SOUND)
}

/// `onUseTick`'s `isLastTickBeforeBackswing` with `remaining` use ticks
/// left, when the brush raises dust.
pub fn is_last_tick_before_backswing(remaining: i32) -> bool {
    (USE_DURATION - remaining + 1) % ANIMATION_DURATION == 5
}

/// `spawnDustParticles`: each dust particle's position and speed for a
/// brush in the right arm or not, `view` the user's view vector.
pub fn dust_particles(
    hit_point: DVec3,
    face: Direction,
    view: DVec3,
    right_arm: bool,
    rng: &mut fastrand::Rng,
) -> Vec<(DVec3, DVec3)> {
    const DELTA_SCALE: f64 = 3.0;
    let flip = if right_arm { 1.0 } else { -1.0 };
    let (xd, zd) = dust_delta(view, face);
    let nudge = f64::from(1.0e-6f32);
    let at = hit_point
        - DVec3::new(
            if face == Direction::West { nudge } else { 0.0 },
            0.0,
            if face == Direction::North { nudge } else { 0.0 },
        );
    (0..rng.i32(7..12))
        .map(|_| {
            let x = xd * flip * DELTA_SCALE * rng.f64();
            let z = zd * flip * DELTA_SCALE * rng.f64();
            (at, DVec3::new(x, 0.0, z))
        })
        .collect()
}

/// `DustParticlesDelta.fromDirection`'s `xd` and `zd`.
fn dust_delta(view: DVec3, face: Direction) -> (f64, f64) {
    match face {
        Direction::Down | Direction::Up => (view.z, -view.x),
        Direction::North => (1.0, -0.1),
        Direction::South => (-1.0, 0.1),
        Direction::West => (-0.1, -1.0),
        Direction::East => (0.1, 1.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dust_rises_on_the_last_tick_of_each_swipe() {
        let dusty: Vec<i32> = (0..=USE_DURATION)
            .rev()
            .filter(|&remaining| is_last_tick_before_backswing(remaining))
            .take(3)
            .collect();
        assert_eq!(dusty, [196, 186, 176]);
    }

    #[test]
    fn dust_sweeps_along_the_face_away_from_the_brushing_arm() {
        let mut rng = fastrand::Rng::with_seed(7);
        let hit = DVec3::new(3.0, 64.5, 0.5);
        let right = dust_particles(hit, Direction::West, DVec3::X, true, &mut rng);
        assert!((7..12).contains(&right.len()));
        for (at, speed) in &right {
            assert!(at.x < hit.x && at.y == hit.y && at.z == hit.z);
            assert!(speed.x <= 0.0 && speed.y == 0.0 && speed.z <= 0.0);
            assert!(speed.z >= -3.0);
        }
        let left = dust_particles(
            hit,
            Direction::Up,
            DVec3::new(0.0, -1.0, 1.0),
            false,
            &mut rng,
        );
        assert!(
            left.iter()
                .all(|(at, speed)| *at == hit && speed.x <= 0.0 && speed.z == 0.0)
        );
    }

    #[test]
    fn suspicious_blocks_have_their_own_sounds() {
        assert_eq!(
            brush_sound("suspicious_gravel"),
            "item.brush.brushing.gravel"
        );
        assert_eq!(brush_sound("stone"), GENERIC_SOUND);
        assert!(brushable_sound("sand").is_none());
    }
}
