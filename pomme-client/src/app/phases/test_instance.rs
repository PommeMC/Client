//! Vanilla `TestInstanceRenderer`: the beam, the box and the error markers of
//! the test instance blocks around the camera.

use glam::{DVec3, Vec3};

use super::beacon_beam::BeaconBeam;
use super::in_game::{GameState, block_state_data_at};
use crate::chat_component::ComponentText;
use crate::player::is_spectator;
use crate::position::BlockPos;
use crate::renderer::gizmo::{self, GizmoText, Gizmos};
use crate::renderer::pipelines::custom_geometry::{
    CustomQuad, CustomRender, CustomTexture, CustomVertex,
};
use crate::world::block_entity::StoredBlockEntity;
use crate::world::structure_block::{self, push_bounding_box};
use crate::world::test_instance::TestInstance;

/// The error cube's growth past its block.
const MARKER_INFLATE: f64 = 0.02;
const MARKER_TEXT_SCALE: f32 = 0.16;
/// `BeaconRenderer.MAX_RENDER_Y`, the height of a beam's last section.
const BEAM_HEIGHT: i32 = 2048;
/// The horizontal distance past which a beam widens to stay visible.
const BEAM_SCALE_DISTANCE: f32 = 96.0;

/// The test instances `TestInstanceRenderer.shouldRender` draws from `eye`:
/// within the beam's horizontal reach or the box's.
fn shown(
    game: &GameState,
    eye: DVec3,
) -> impl Iterator<Item = (BlockPos, &StoredBlockEntity, &TestInstance)> {
    // `getEffectiveRenderDistance`, in blocks.
    let chunks = match game.server_render_distance {
        0 => game.last_render_distance,
        server => server.min(game.last_render_distance),
    };
    let beam_reach = f64::from(chunks * 16);
    let reach = beam_reach.max(structure_block::VIEW_DISTANCE);
    game.chunk_store
        .block_entities
        .near(eye, reach)
        .filter_map(move |(&pos, be)| {
            let test = be.test_instance.as_deref()?;
            let center = pos.center();
            let flat = DVec3::new(center.x - eye.x, 0.0, center.z - eye.z);
            let in_reach =
                flat.length() < beam_reach || center.distance(eye) < structure_block::VIEW_DISTANCE;
            (in_reach && block_state_data_at(game, pos).id() == "test_instance_block")
                .then_some((pos, be, test))
        })
}

/// The box, for those who can use the block, and the error markers, for
/// everyone.
pub fn push_gizmos(game: &GameState, eye: DVec3, out: &mut Gizmos) {
    let boxes = game.player.can_use_game_master_blocks() || is_spectator(game.player.game_mode);
    for (pos, _, test) in shown(game, eye) {
        if boxes {
            let (offset, size) = test.renderable_box(test.info(&game.registries));
            push_bounding_box(&mut out.lines, pos.corner().as_ivec3() + offset, size);
        }
        out.texts.extend(test.errors.iter().map(|error| GizmoText {
            pos: error.pos.corner() + DVec3::new(0.5, 1.2, 0.5),
            text: error.text.plain_text(),
            scale: MARKER_TEXT_SCALE,
        }));
    }
}

/// The status beams and the error cubes, positions from `anchor`.
pub fn push_quads(
    game: &GameState,
    eye: DVec3,
    anchor: DVec3,
    partial_tick: f32,
    quads: &mut Vec<CustomQuad>,
) {
    let animation_time = game.sky_state.game_time.rem_euclid(40) as f32 + partial_tick;
    for (pos, _, test) in shown(game, eye) {
        if let Some(color) = test.beam_color(test.info(&game.registries)) {
            let center = pos.center();
            let flat = (center.x - eye.x).hypot(center.z - eye.z) as f32;
            // TODO: `BeaconRenderer.extract` keeps the scale at 1 while
            // scoping through a spyglass.
            let scale = (flat / BEAM_SCALE_DISTANCE).max(1.0);
            BeaconBeam {
                texture: CustomTexture::BeaconBeam,
                scale: 1.0,
                animation_time,
                start: 0,
                height: BEAM_HEIGHT,
                color,
                solid_radius: 0.2 * scale,
                glow_radius: 0.25 * scale,
            }
            .push(quads, (pos.corner() - anchor).as_vec3());
        }
        for error in &test.errors {
            push_error_cube(quads, (error.pos.corner() - anchor).as_vec3());
        }
    }
}

/// The filled cuboid marking a failed position, its block's corner at
/// `origin`.
fn push_error_cube(quads: &mut Vec<CustomQuad>, origin: Vec3) {
    let [alpha, red, green, blue] = gizmo::color_from_float(0.375, 1.0, 0.0, 0.0).to_be_bytes();
    let min = origin - Vec3::splat(MARKER_INFLATE as f32);
    let max = origin + Vec3::splat(1.0 + MARKER_INFLATE as f32);
    // Each face's corners, as bit sets picking `max` over `min` for x, y, z.
    const FACES: [[u8; 4]; 6] = [
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    quads.extend(FACES.map(|face| CustomQuad {
        texture: CustomTexture::White,
        render: CustomRender::GizmoFill,
        corners: face.map(|corner| {
            let pick = |bit, axis: usize| {
                if corner & bit == 0 {
                    min[axis]
                } else {
                    max[axis]
                }
            };
            CustomVertex {
                position: [pick(1, 0), pick(2, 1), pick(4, 2)],
                uv: [0.0, 0.0],
                color: [red, green, blue, alpha],
                normal: [0; 4],
                light: 0.0,
            }
        }),
    }));
}
