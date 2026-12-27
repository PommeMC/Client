//! Vanilla `DisplayRenderer`: a display entity turned by its billboard and
//! transformation, then its block, item or text.

use glam::{DVec3, Mat4};
use pomme_registry::builtin::EntityKind;

use super::non_living::{Frame, NonLivingRenders};
use crate::entity::components::Position;
use crate::entity::display::{
    Billboard, DisplayRender, DisplayState, FLAG_SEE_THROUGH, FLAG_SHADOW,
    FLAG_USE_DEFAULT_BACKGROUND,
};
use crate::entity::non_living::NonLivingEntity;
use crate::renderer::Renderer;
use crate::renderer::chunk::block_lighter::LightLevels;
use crate::renderer::pipelines::entity_renderer::NO_OVERLAY;
use crate::renderer::pipelines::glint::Foil;
use crate::renderer::pipelines::item_entity::ItemRenderInfo;
use crate::renderer::pipelines::text_display::TextDisplayRenderInfo;

/// `submitInner`'s default text background: `getBackgroundOpacity(0.25f)`
/// with the chat-only text background option on, as it is by default.
const DEFAULT_BACKGROUND: u32 = ((0.25 * 255.0) as u32) << 24;

/// `DisplayRenderer.submit`, after `shouldRender` and `extractRenderState`.
#[allow(clippy::too_many_arguments)]
pub(super) fn push(
    out: &mut NonLivingRenders,
    renderer: &mut Renderer,
    frame: &Frame<'_>,
    e: &NonLivingEntity,
    position: Position,
    partial: f32,
    light: LightLevels,
    outline: Option<u32>,
) {
    let Some(display) = e.display.as_deref() else {
        return;
    };
    if !should_render(frame, display, e, position) {
        return;
    }
    let progress = display.interpolation_progress(e.tick_count, partial);
    let Some(render) = display.render(progress) else {
        return;
    };
    // `getSkyLightLevel` and `getBlockLightLevel`: the override's halves.
    let light = render.brightness.map_or(light, |packed| {
        LightLevels::new(((packed >> 20) & 0xF) as u8, ((packed >> 4) & 0xF) as u8)
    });
    // `getTeamColor`: the override colours the glow.
    let outline = outline.map(|team| display.glow_color().unwrap_or(team));
    // `extractShadow`, whether or not there's anything to draw.
    if render.shadow_radius > 0.0 {
        super::non_living::push_shadow(
            out,
            e,
            position,
            (render.shadow_radius.min(32.0), render.shadow_strength),
        );
    }
    let pose = Mat4::from_translation((*position - frame.anchor).as_vec3())
        * orientation(&render, e, frame, partial)
        * render.transformation.matrix();
    match e.kind {
        EntityKind::BlockDisplay => {
            let table = frame.block_render.block_state_table();
            let Some(block) = e
                .block_state
                .and_then(|id| table.try_state(id))
                .and_then(|state| renderer.block_model(frame.block_render, state))
            else {
                return;
            };
            out.items
                .push(block.submit(pose, light, NO_OVERLAY, outline));
        }
        EntityKind::ItemDisplay => {
            let Some(stack) = &e.item else {
                return;
            };
            let Some((item_name, tints, transform)) = renderer.item_context_draw(
                stack,
                crate::world::block::item_model::DisplayContext::from_id(display.item_context),
            ) else {
                return;
            };
            out.items.push(ItemRenderInfo {
                item_name,
                outline_color: outline,
                tints,
                model_matrix: pose * Mat4::from_rotation_y(std::f32::consts::PI) * transform,
                light,
                overlay: NO_OVERLAY,
                foil: Foil::of(stack),
            });
        }
        EntityKind::TextDisplay => out.text_displays.push(TextDisplayRenderInfo {
            pose,
            spans: display.text.clone(),
            line_width: display.line_width as f32,
            align: display.align(),
            shadow: display.has_flag(FLAG_SHADOW),
            see_through: display.has_flag(FLAG_SEE_THROUGH),
            opacity: render.text_opacity,
            background: if display.has_flag(FLAG_USE_DEFAULT_BACKGROUND) {
                DEFAULT_BACKGROUND
            } else {
                render.background as u32
            },
            light,
        }),
        _ => {}
    }
}

/// `EntityRenderer.shouldRender`: within `shouldRenderAtSqrDistance`, then,
/// unless its width or height is 0 (`affectedByCulling`), its culling box
/// (`getInterpolatedBoundingBox`) in view.
fn should_render(
    frame: &Frame<'_>,
    display: &DisplayState,
    e: &NonLivingEntity,
    position: Position,
) -> bool {
    if !display.in_view_range(e.position.distance_squared(frame.camera)) {
        return false;
    }
    if display.width == 0.0 || display.height == 0.0 {
        return true;
    }
    let half = f64::from(display.width) / 2.0;
    super::non_living::in_frustum(
        frame.camera,
        &frame.frustum,
        *position - DVec3::new(half, 0.0, half),
        *position + DVec3::new(half, f64::from(display.height), half),
    )
}

/// `calculateOrientation`: `rotationYXZ` of the entity's or the camera's yaw
/// and pitch, by which the billboard follows.
fn orientation(
    render: &DisplayRender,
    e: &NonLivingEntity,
    frame: &Frame<'_>,
    partial: f32,
) -> Mat4 {
    let entity_rot = (e.lerped_y_rot(partial), e.lerped_x_rot(partial));
    let (y_rot, x_rot) = billboard_rotation(render.billboard, frame.camera_rot, entity_rot);
    Mat4::from_rotation_y(-y_rot.to_radians()) * Mat4::from_rotation_x(x_rot.to_radians())
}

/// The yaw and pitch a billboard turns a display by, from the camera's and
/// the entity's.
fn billboard_rotation(
    billboard: Billboard,
    (camera_y_rot, camera_x_rot): (f32, f32),
    (entity_y_rot, entity_x_rot): (f32, f32),
) -> (f32, f32) {
    match billboard {
        Billboard::Fixed => (entity_y_rot, entity_x_rot),
        Billboard::Horizontal => (entity_y_rot, -camera_x_rot),
        Billboard::Vertical => (camera_y_rot - 180.0, entity_x_rot),
        Billboard::Center => (camera_y_rot - 180.0, -camera_x_rot),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each billboard takes the camera's yaw, pitch or both, turned to face
    /// it, and the entity's for the rest.
    #[test]
    fn billboards_follow_the_camera_on_their_axes() {
        let (camera, entity) = ((30.0, 20.0), (90.0, 10.0));
        let turn = |billboard| billboard_rotation(billboard, camera, entity);
        assert_eq!(turn(Billboard::Fixed), (90.0, 10.0));
        assert_eq!(turn(Billboard::Horizontal), (90.0, -20.0));
        assert_eq!(turn(Billboard::Vertical), (-150.0, 10.0));
        assert_eq!(turn(Billboard::Center), (-150.0, -20.0));
    }
}
