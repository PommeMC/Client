//! Wind charge: `WindChargeModel` and its `setupAnim`. `WindChargeRenderer`
//! has no `scale(-1, -1, 1)`, so it bakes in vanilla's literal space.

use std::f32::consts::FRAC_PI_4;

use glam::Vec3;

use super::{BakedEntityModel, PartAnim, bake_model_y_up, part_index, rotated, vbox, vpart};

/// `WindChargeModel.ROTATION_SPEED`, degrees a tick.
const ROTATION_SPEED: f32 = 16.0;

/// Vanilla `WindChargeModel.createBodyLayer`, 64x32.
pub fn bake_wind_charge_model() -> BakedEntityModel {
    bake_model_y_up(
        vec![
            vpart("bone", None, Vec3::ZERO, vec![]),
            rotated(
                vpart(
                    "wind",
                    Some(0),
                    Vec3::ZERO,
                    vec![
                        vbox((15, 20), (-4.0, -1.0, -4.0), (8.0, 2.0, 8.0)),
                        vbox((0, 9), (-3.0, -2.0, -3.0), (6.0, 4.0, 6.0)),
                    ],
                ),
                Vec3::new(0.0, -FRAC_PI_4, 0.0),
            ),
            vpart(
                "wind_charge",
                Some(0),
                Vec3::ZERO,
                vec![vbox((0, 0), (-2.0, -2.0, -2.0), (4.0, 4.0, 4.0))],
            ),
        ],
        64,
        32,
    )
}

/// Vanilla `WindChargeModel.setupAnim`: the wind and the charge spin
/// opposite ways.
pub fn compute_wind_charge_anim(model: &BakedEntityModel, age_in_ticks: f32) -> PartAnim {
    let spin = (age_in_ticks * ROTATION_SPEED).to_radians();
    PartAnim {
        rotation: vec![
            (part_index(&model.parts, "wind"), Vec3::new(0.0, spin, 0.0)),
            (
                part_index(&model.parts, "wind_charge"),
                Vec3::new(0.0, -spin, 0.0),
            ),
        ],
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The wind replaces its rest turn with the spin, and a full turn takes
    /// 22.5 ticks.
    #[test]
    fn the_wind_and_charge_spin_opposite_ways() {
        let model = bake_wind_charge_model();
        let wind = part_index(&model.parts, "wind");
        let charge = part_index(&model.parts, "wind_charge");
        let at = |age| {
            let anim = compute_wind_charge_anim(&model, age);
            let find = |part| {
                anim.rotation
                    .iter()
                    .find(|&&(i, _)| i == part)
                    .map(|&(_, r)| r.y)
            };
            (find(wind).expect("wind"), find(charge).expect("charge"))
        };
        assert_eq!(at(0.0), (0.0, 0.0));
        let (wind_y, charge_y) = at(5.0);
        assert!((wind_y - 80.0_f32.to_radians()).abs() < 1e-5);
        assert_eq!(charge_y, -wind_y);
        let (turn, _) = at(22.5);
        assert!((turn - std::f32::consts::TAU).abs() < 1e-4);
    }
}
