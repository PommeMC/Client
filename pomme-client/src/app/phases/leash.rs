//! Vanilla's leads: `EntityRenderer.extractRenderState` finds where each
//! leashed entity's lead starts and ends, and `LeashFeatureRenderer` draws
//! it as a ribbon of 24 steps.

use glam::{DVec3, FloatExt as _, Vec3};
use pomme_registry::builtin::EntityKind;

use super::in_game::GameState;
use crate::entity::components::{LookDirection, Position};
use crate::entity::dimensions::EntityDimensions;
use crate::entity::leash::{
    LeashBody, PlayerHold, RopeHolder, is_quad_connection, leash_offset, quad_leash_holder_offsets,
    quad_leash_offsets, y_rot,
};
use crate::entity::light::entity_light;
use crate::entity::{LivingEntity, is_camel, lerp_angle, living_entity_dimensions};
use crate::renderer::chunk::block_lighter::{LightLevels, WorldLight};
use crate::renderer::chunk::occlusion_graph::aabb_in_frustum;
use crate::renderer::entity_model::pack_normal;
use crate::renderer::pipelines::custom_geometry::{
    CustomQuad, CustomRender, CustomTexture, CustomVertex,
};

/// `LeashFeatureRenderer.LEASH_RENDER_STEPS`.
const STEPS: u8 = 24;
/// `LeashFeatureRenderer.LEASH_WIDTH`.
const WIDTH: f32 = 0.05;
/// The rope's colour, `LeashFeatureRenderer.addVertexPair`.
const COLOR: [f32; 3] = [0.5, 0.4, 0.3];
/// The darker steps' share of it.
const DARK: f32 = 0.7;

/// `EntityRenderState.LeashState`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeashState {
    pub start: DVec3,
    pub end: DVec3,
    pub start_light: LightLevels,
    pub end_light: LightLevels,
    pub slack: bool,
}

/// What an end of a lead reads off the entity it ties to.
struct End {
    kind: EntityKind,
    position: DVec3,
    body_y_rot_deg: f32,
    body: LeashBody,
    light: LightLevels,
    /// Where a single lead ties on this entity, before its yaw.
    offset: DVec3,
}

/// What a frame's ropes read off the game.
pub struct View<'a> {
    pub game: &'a GameState,
    pub world_light: &'a WorldLight<'a>,
    pub partial: f32,
    pub main_hand_right: bool,
    pub first_person: bool,
    pub camera: DVec3,
    /// Planes relative to `camera`.
    pub frustum: [[f32; 4]; 6],
    pub anchor: DVec3,
}

/// `EntityRenderer.extractRenderState`'s lead of an entity at `start`: one
/// slack rope to the holder's `rope_hold`, or four taut ones between the
/// corners of a quad connection.
fn states(leashed: &End, holder: &End, rope: &RopeHolder) -> Vec<LeashState> {
    let yaw = leashed.body_y_rot_deg.to_radians();
    let state = |start: DVec3, end: DVec3, slack| LeashState {
        start,
        end,
        start_light: leashed.light,
        end_light: holder.light,
        slack,
    };
    if is_quad_connection(leashed.kind, holder.kind) {
        let holder_yaw = holder.body_y_rot_deg.to_radians();
        let starts = quad_leash_offsets(leashed.kind, leashed.body);
        let ends = quad_leash_holder_offsets(holder.kind, holder.body);
        starts
            .into_iter()
            .zip(ends)
            .map(|(start, end)| {
                state(
                    leashed.position + y_rot(start, -yaw),
                    holder.position + y_rot(end, -holder_yaw),
                    false,
                )
            })
            .collect()
    } else {
        let start = leashed.position + y_rot(leashed.offset, -yaw);
        vec![state(start, rope.rope_hold_position(), true)]
    }
}

/// `LeashFeatureRenderer.addVertexPair`'s colour, flat over each step as
/// `rendertype_leash`'s `flat` colour is.
fn step_color(k: u8, backwards: bool) -> [u8; 4] {
    let modifier = if k % 2 == u8::from(backwards) {
        DARK
    } else {
        1.0
    };
    let [r, g, b] = COLOR.map(|c| (c * modifier * 255.0).floor() as u8);
    [r, g, b, 255]
}

/// `LeashFeatureRenderer.prepare`: the forward pass and the way back, as one
/// triangle strip of pairs, each step a quad of the pair it ends on.
pub fn push_rope(quads: &mut Vec<CustomQuad>, anchor: DVec3, state: &LeashState) {
    let delta = state.end - state.start;
    let (dx, dy, dz) = (delta.x as f32, delta.y as f32, delta.z as f32);
    let offset_factor = (dx * dx + dz * dz).sqrt().recip() * WIDTH / 2.0;
    if !offset_factor.is_finite() {
        return;
    }
    let (dx_off, dz_off) = (dz * offset_factor, dx * offset_factor);
    let origin = (state.start - anchor).as_vec3();
    let normal = pack_normal(Vec3::ZERO);
    let mut pairs = Vec::with_capacity(2 * (usize::from(STEPS) + 1));
    for (backwards, fudge) in [(false, WIDTH), (true, 0.0)] {
        for step in 0..=STEPS {
            let k = if backwards { STEPS - step } else { step };
            let progress = f32::from(k) / f32::from(STEPS);
            let light = |start: u8, end: u8| {
                (f32::from(start) + progress * (f32::from(end) - f32::from(start))) as u8
            };
            let light = LightLevels::new(
                light(state.start_light.sky(), state.end_light.sky()),
                light(state.start_light.block(), state.end_light.block()),
            )
            .lane();
            let color = step_color(k, backwards);
            let y = if !state.slack {
                dy * progress
            } else if dy > 0.0 {
                dy * progress * progress
            } else {
                dy - dy * (1.0 - progress) * (1.0 - progress)
            };
            let vertex = |x: f32, y: f32, z: f32| CustomVertex {
                position: (origin + Vec3::new(x, y, z)).into(),
                uv: [0.0; 2],
                color,
                normal,
                light,
            };
            let x = dx * progress;
            let z = dz * progress;
            pairs.push([
                vertex(x - dx_off, y + fudge, z + dz_off),
                vertex(x + dx_off, y + WIDTH - fudge, z - dz_off),
            ]);
        }
    }
    let quad = |corners| CustomQuad {
        texture: CustomTexture::White,
        render: CustomRender::CutoutNoCull,
        corners,
    };
    for (i, window) in pairs.windows(2).enumerate() {
        let [[a0, b0], [a1, b1]] = [window[0], window[1]];
        let flat = |vertex: CustomVertex| CustomVertex {
            color: a1.color,
            light: a1.light,
            ..vertex
        };
        let [a0, b0, a1, b1] = [a0, b0, a1, b1].map(flat);
        if i == usize::from(STEPS) {
            // The turn at the far end joins crossed corners, which the strip
            // draws as two triangles of its own.
            quads.push(quad([a0, b0, a1, a1]));
            quads.push(quad([b0, a1, b1, b1]));
        } else {
            quads.push(quad([a0, b0, b1, a1]));
        }
    }
}

fn living_end(view: &View, e: &LivingEntity) -> End {
    let partial = view.partial;
    let position = e.prev_position.lerp(e.position, f64::from(partial));
    let eye = e.eye_position(partial);
    let dims = living_entity_dimensions(e);
    let body = LeashBody {
        width: dims.width,
        height: dims.height,
        eye_height: (eye.y - position.y) as f32,
        is_baby: e.is_baby,
    };
    let offset = if is_camel(e.entity_type) {
        e.camel
            .leash_offset(partial, body.height, body.width, body.is_baby)
    } else {
        leash_offset(e.entity_type, body)
    };
    End {
        kind: e.entity_type,
        position: *position,
        body_y_rot_deg: lerp_angle(e.prev_body_y_rot_deg, e.body_y_rot_deg, partial),
        body,
        light: entity_light(
            view.world_light,
            e.entity_type,
            eye,
            e.on_fire_flag(),
            e.dark_ticks,
        ),
        offset,
    }
}

/// The holder's end and the point its rope ties to, if `id` is there to hold.
fn holder(view: &View, id: i32) -> Option<(End, RopeHolder)> {
    let game = view.game;
    let partial = view.partial;
    if id == game.player.entity_id {
        return Some(local_player_holder(view));
    }
    if let Some(e) = game.entity_store.living.get(&id) {
        let end = living_end(view, e);
        let rope = match e.entity_type {
            EntityKind::Player => RopeHolder::Player(remote_player_hold(view, e, &end)),
            EntityKind::Villager | EntityKind::WanderingTrader => RopeHolder::Villager {
                position: end.position,
                body_y_rot_deg: end.body_y_rot_deg,
                height: end.body.height,
            },
            _ => RopeHolder::Other {
                position: end.position,
                eye_height: end.body.eye_height,
            },
        };
        return Some((end, rope));
    }
    let knot = game
        .non_living_store
        .get(id)
        .filter(|e| e.is_leash_knot())?;
    let position = *knot.lerped_position(partial);
    let eye_height = EntityDimensions::eye_height(EntityKind::LeashKnot);
    let dims = EntityDimensions::of(EntityKind::LeashKnot);
    let eye = position + DVec3::new(0.0, f64::from(eye_height), 0.0);
    let end = End {
        kind: EntityKind::LeashKnot,
        position,
        body_y_rot_deg: 0.0,
        body: LeashBody {
            width: dims.width,
            height: dims.height,
            eye_height,
            is_baby: false,
        },
        light: entity_light(
            view.world_light,
            EntityKind::LeashKnot,
            Position::new(eye.x, eye.y, eye.z),
            false,
            0,
        ),
        offset: DVec3::ZERO,
    };
    Some((end, RopeHolder::Knot { position }))
}

/// `Player.getRopeHoldPosition` of another player.
fn remote_player_hold(view: &View, e: &LivingEntity, end: &End) -> PlayerHold {
    let partial = view.partial;
    let head_yaw = lerp_angle(e.prev_head_y_rot_deg, e.head_y_rot_deg, partial);
    let head_pitch = e
        .prev_look_dir
        .x_rot_deg()
        .lerp(e.look_dir.x_rot_deg(), partial);
    PlayerHold {
        position: end.position,
        right_handed: !e.left_handed,
        partial,
        x_rot_deg: e.look_dir.x_rot_deg(),
        prev_x_rot_deg: e.prev_look_dir.x_rot_deg(),
        body_y_rot_deg: end.body_y_rot_deg,
        height: e.crouched_height().unwrap_or(end.body.height),
        crouching: e.is_crouching,
        visually_swimming: false,
        gliding: e.is_fall_flying.then(|| {
            (
                DVec3::from(LookDirection::new(head_yaw, head_pitch).as_vec()),
                e.velocity,
            )
        }),
        first_person: None,
    }
}

/// The local player as a holder, `LocalPlayer.getRopeHoldPosition` in first
/// person.
fn local_player_holder(view: &View) -> (End, RopeHolder) {
    let game = view.game;
    let player = &game.player;
    let partial = view.partial;
    let position = *player
        .prev_position
        .lerp(player.position, f64::from(partial));
    let eye_height = player.target_eye_height();
    let eye = position + DVec3::new(0.0, f64::from(eye_height), 0.0);
    let height = player.height() as f32;
    let body_y_rot_deg = lerp_angle(player.prev_body_y_rot, player.body_y_rot, partial);
    let head_yaw = lerp_angle(
        player.prev_look_dir.y_rot_deg(),
        player.look_dir.y_rot_deg(),
        partial,
    );
    let head_pitch = player
        .prev_look_dir
        .x_rot_deg()
        .lerp(player.look_dir.x_rot_deg(), partial);
    let hold = PlayerHold {
        position,
        right_handed: view.main_hand_right,
        partial,
        x_rot_deg: player.look_dir.x_rot_deg(),
        prev_x_rot_deg: player.prev_look_dir.x_rot_deg(),
        body_y_rot_deg,
        height,
        crouching: player.crouching,
        visually_swimming: player.swimming_pose,
        gliding: player.fall_flying.then(|| {
            (
                DVec3::from(LookDirection::new(head_yaw, head_pitch).as_vec()),
                *player.velocity,
            )
        }),
        first_person: view.first_person.then(|| {
            (
                eye,
                player.look_dir.y_rot_deg(),
                player.prev_look_dir.y_rot_deg(),
            )
        }),
    };
    let end = End {
        kind: EntityKind::Player,
        position,
        body_y_rot_deg,
        body: LeashBody {
            width: EntityDimensions::of(EntityKind::Player).width,
            height,
            eye_height,
            is_baby: false,
        },
        light: entity_light(
            view.world_light,
            EntityKind::Player,
            Position::new(eye.x, eye.y, eye.z),
            player.on_fire,
            0,
        ),
        offset: DVec3::ZERO,
    };
    (end, RopeHolder::Player(hold))
}

/// Adds every lead in view to `quads`.
pub fn push_ropes(quads: &mut Vec<CustomQuad>, view: &View) {
    let game = view.game;
    for (&id, &holder_id) in &game.leash_holders {
        let Some(leashed) = game.entity_store.living.get(&id) else {
            continue;
        };
        let Some((holder_end, rope)) = holder(view, holder_id) else {
            continue;
        };
        let leashed_end = living_end(view, leashed);
        for state in states(&leashed_end, &holder_end, &rope) {
            if in_view(view, &state) {
                push_rope(quads, view.anchor, &state);
            }
        }
    }
}

/// `EntityRenderer.shouldRender`'s frustum test, over the box a rope spans
/// instead of its two entities' boxes.
fn in_view(view: &View, state: &LeashState) -> bool {
    let corner = |at: DVec3| (at - view.camera).as_vec3().to_array();
    let (min, max) = (state.start.min(state.end), state.start.max(state.end));
    aabb_in_frustum(&corner(min - 0.5), &corner(max + 0.5), &view.frustum)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rope(start: DVec3, end: DVec3, slack: bool) -> Vec<CustomQuad> {
        let mut quads = Vec::new();
        let state = LeashState {
            start,
            end,
            start_light: LightLevels::new(15, 0),
            end_light: LightLevels::new(0, 15),
            slack,
        };
        push_rope(&mut quads, DVec3::ZERO, &state);
        quads
    }

    #[test]
    fn a_rope_is_a_strip_there_and_back_with_a_crossed_turn() {
        let quads = rope(DVec3::ZERO, DVec3::new(2.0, 0.0, 0.0), true);
        assert_eq!(quads.len(), 2 * usize::from(STEPS) + 2);
        assert!(
            quads
                .iter()
                .all(|quad| quad.texture == CustomTexture::White)
        );
    }

    #[test]
    fn the_first_pair_straddles_the_start_by_the_rope_width() {
        let quads = rope(DVec3::ZERO, DVec3::new(2.0, 0.0, 0.0), true);
        let [a, b, ..] = quads[0].corners;
        assert_eq!(a.position, [0.0, WIDTH, WIDTH / 2.0]);
        assert_eq!(b.position, [0.0, 0.0, -WIDTH / 2.0]);
        let reach = Vec3::from(quads[usize::from(STEPS) - 1].corners[2].position);
        assert_eq!(reach.x, 2.0);
    }

    #[test]
    fn a_slack_rope_sags_below_a_taut_one() {
        let end = DVec3::new(4.0, -2.0, 0.0);
        let midpoint = |slack| {
            let quads = rope(DVec3::ZERO, end, slack);
            quads[usize::from(STEPS) / 2 - 1].corners[2].position[1]
        };
        assert!(midpoint(true) < midpoint(false));
        assert_eq!(midpoint(false), -1.0);
    }

    #[test]
    fn steps_alternate_between_the_two_shades() {
        let quads = rope(DVec3::ZERO, DVec3::new(2.0, 0.0, 0.0), false);
        let shade = |i: usize| quads[i].corners[0].color;
        assert_eq!(shade(0), shade(2));
        assert_ne!(shade(0), shade(1));
        assert_eq!(shade(0), [127, 102, 76, 255]);
        assert_eq!(shade(1), [89, 71, 53, 255]);
    }

    #[test]
    fn the_light_runs_from_one_end_to_the_other() {
        let quads = rope(DVec3::ZERO, DVec3::new(2.0, 0.0, 0.0), false);
        let light = |i: usize| quads[i].corners[3].light;
        assert_eq!(
            light(usize::from(STEPS) - 1),
            LightLevels::new(0, 15).lane()
        );
        assert_eq!(light(0), LightLevels::new(14, 0).lane());
    }

    #[test]
    fn a_straight_up_rope_draws_nothing() {
        assert!(rope(DVec3::ZERO, DVec3::new(0.0, 3.0, 0.0), true).is_empty());
    }

    #[test]
    fn a_single_lead_starts_at_the_leashed_entitys_own_offset() {
        let body = LeashBody {
            width: 1.7,
            height: 2.375,
            eye_height: 2.1,
            is_baby: false,
        };
        let offset = DVec3::new(0.0, 1.8, 0.952);
        let leashed = End {
            kind: EntityKind::Camel,
            position: DVec3::new(10.0, 60.0, 10.0),
            body_y_rot_deg: 90.0,
            body,
            light: LightLevels::new(15, 0),
            offset,
        };
        let holder = End {
            kind: EntityKind::Camel,
            position: DVec3::new(10.0, 60.0, 10.0),
            body_y_rot_deg: 90.0,
            body,
            light: LightLevels::new(15, 0),
            offset: DVec3::ZERO,
        };
        let rope = RopeHolder::Other {
            position: DVec3::new(10.0, 61.0, 12.0),
            eye_height: 1.5,
        };
        let lead = states(&leashed, &holder, &rope);
        assert_eq!(lead.len(), 1);
        assert!(lead[0].slack);
        // A quarter turn puts the forward reach along -x, as `Vec3.yRot` does.
        assert!((lead[0].start.x - (10.0 - offset.z)).abs() < 1.0e-5);
        assert!((lead[0].start.y - (60.0 + offset.y)).abs() < 1.0e-5);
        assert!((lead[0].start.z - 10.0).abs() < 1.0e-5);
    }
}
