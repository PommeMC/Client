//! Vanilla `GuardianRenderer.renderBeam`: the guardian's attack beam, two
//! crossed strips spinning along it and a cap at the target.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use glam::{Mat4, Vec3};

use crate::physics::movement::{mth_cos, mth_sin};
use crate::renderer::chunk::block_lighter::LightLevels;
use crate::renderer::entity_model::GuardianBeam;
use crate::renderer::pipelines::custom_geometry::{
    CustomQuad, CustomRender, CustomTexture, CustomVertex,
};

/// The beam of a guardian standing at `origin` (anchor-relative), its
/// colour warming as it charges and its texture scrolling with time.
pub fn push_beam(quads: &mut Vec<CustomQuad>, origin: Vec3, beam: GuardianBeam) {
    let length = beam.vector.length() + 1.0;
    let dir = beam.vector.normalize_or_zero();
    let x_rot = dir.y.acos();
    let y_rot = FRAC_PI_2 - dir.z.atan2(dir.x);
    let pose = Mat4::from_translation(origin + Vec3::Y * beam.eye_height)
        * Mat4::from_rotation_y(y_rot)
        * Mat4::from_rotation_x(x_rot);
    let normal = pose.transform_vector3(Vec3::Y).normalize_or_zero() * 127.0;
    let normal = [normal.x as i8, normal.y as i8, normal.z as i8, 0];
    let rot = beam.time * 0.05 * -1.5;
    let color_scale = beam.scale * beam.scale;
    let color = [
        (64 + (color_scale * 191.0) as i32) as u8,
        (32 + (color_scale * 191.0) as i32) as u8,
        (128 - (color_scale * 64.0) as i32) as u8,
        255,
    ];
    let light = LightLevels::new(15, 15).lane();
    let vertex = |x: f32, y: f32, z: f32, u: f32, v: f32| CustomVertex {
        position: pose.transform_point3(Vec3::new(x, y, z)).to_array(),
        uv: [u, v],
        color,
        normal,
        light,
    };
    // The corner `angle` round, `radius` out.
    let at =
        |angle: f32, radius: f32| (mth_cos(rot + angle) * radius, mth_sin(rot + angle) * radius);
    let (w, e, n, s) = (
        at(PI, 0.2),
        at(0.0, 0.2),
        at(FRAC_PI_2, 0.2),
        at(4.712389, 0.2),
    );
    let (wn, en, ws, es) = (
        at(2.3561945, 0.282),
        at(FRAC_PI_4, 0.282),
        at(3.926991, 0.282),
        at(5.4977875, 0.282),
    );
    let min_v = -1.0 + beam.time * 0.5 % 1.0;
    let max_v = min_v + length * 2.5;
    let cap_v = if beam.time.floor() as i32 % 2 == 0 {
        0.5
    } else {
        0.0
    };
    let quad = |corners| CustomQuad {
        texture: CustomTexture::GuardianBeam,
        render: CustomRender::CutoutNoCull,
        corners,
    };
    quads.extend([
        quad([
            vertex(w.0, length, w.1, 0.4999, max_v),
            vertex(w.0, 0.0, w.1, 0.4999, min_v),
            vertex(e.0, 0.0, e.1, 0.0, min_v),
            vertex(e.0, length, e.1, 0.0, max_v),
        ]),
        quad([
            vertex(n.0, length, n.1, 0.4999, max_v),
            vertex(n.0, 0.0, n.1, 0.4999, min_v),
            vertex(s.0, 0.0, s.1, 0.0, min_v),
            vertex(s.0, length, s.1, 0.0, max_v),
        ]),
        quad([
            vertex(wn.0, length, wn.1, 0.5, cap_v + 0.5),
            vertex(en.0, length, en.1, 1.0, cap_v + 0.5),
            vertex(es.0, length, es.1, 1.0, cap_v),
            vertex(ws.0, length, ws.1, 0.5, cap_v),
        ]),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The strips run from the eye to one block past the target.
    #[test]
    fn the_beam_reaches_past_its_target() {
        let mut quads = Vec::new();
        let beam = GuardianBeam {
            vector: Vec3::new(3.0, 0.0, 4.0),
            eye_height: 0.5,
            time: 0.0,
            scale: 1.0,
        };
        push_beam(&mut quads, Vec3::ZERO, beam);
        assert_eq!(quads.len(), 3);
        let top = (Vec3::from(quads[0].corners[0].position)
            + Vec3::from(quads[0].corners[3].position))
            / 2.0;
        let expected = Vec3::Y * 0.5 + Vec3::new(3.0, 0.0, 4.0) * 1.2;
        assert!((top - expected).length() < 0.01, "{top}");
        assert_eq!(quads[0].corners[0].color, [255, 223, 64, 255]);
    }
}
