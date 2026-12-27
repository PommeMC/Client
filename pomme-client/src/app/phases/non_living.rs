//! Each frame's draws for the non-living entities
//! ([`crate::entity::non_living`]), as their vanilla renderers'
//! `extractRenderState` and `submit` build them: arrows and tridents through
//! the entity model pipeline, thrown items, fireworks, item frames and lit
//! TNT through the item one, falling blocks as moving blocks, paintings and
//! orbs as custom geometry.

use glam::{DVec3, Mat3, Mat4, Vec3};
use pomme_registry::builtin::EntityKind;

use super::lightning;
use crate::entity::components::Position;
use crate::entity::dimensions::EntityDimensions;
use crate::entity::light::entity_light;
use crate::entity::minecart::{is_minecart, rail_points};
use crate::entity::non_living::{
    self, NonLivingEntity, PaintingShape, is_arrow, is_hurting_projectile, is_item_frame,
    is_wind_charge,
};
use crate::position::BlockPos;
use crate::renderer::Renderer;
use crate::renderer::chunk::block_lighter::{self, LightLevels, WorldLight};
use crate::renderer::chunk::mesher::MeshDispatcher;
use crate::renderer::chunk::moving_blocks::MovingBlockRender;
use crate::renderer::entity_model::{
    leash_knot_body_transform, llama_spit_body_transform, pack_normal, wither_skull_body_transform,
};
use crate::renderer::pipelines::custom_geometry::{
    CustomQuad, CustomRender, CustomTexture, CustomVertex,
};
use crate::renderer::pipelines::entity_renderer::{
    EntityRenderInfo, MAX_OVERLAYS, NO_OVERLAY, white_overlay,
};
use crate::renderer::pipelines::entity_shadow::ShadowCaster;
use crate::renderer::pipelines::item_entity::ItemRenderInfo;
use crate::world::block::item_model::DisplayContext;
use crate::world::block::render_assets::BlockRenderView;

/// The draws one frame's non-living entities add.
#[derive(Default)]
pub struct NonLivingRenders {
    pub entities: Vec<EntityRenderInfo>,
    pub items: Vec<ItemRenderInfo>,
    pub quads: Vec<CustomQuad>,
    pub moving_blocks: Vec<MovingBlockRender>,
    pub shadows: Vec<ShadowCaster>,
    pub text_displays: Vec<crate::renderer::pipelines::text_display::TextDisplayRenderInfo>,
}

/// `ExperienceOrbRenderer`'s `shadowRadius` and `shadowStrength`.
const ORB_SHADOW: (f32, f32) = (0.15, 0.75);
/// `TntRenderer`'s, `FallingBlockRenderer`'s and `EndCrystalRenderer`'s
/// `shadowRadius`, and the default `shadowStrength`.
const BLOCK_SHADOW: (f32, f32) = (0.5, 1.0);
/// `AbstractMinecartRenderer`'s `shadowRadius`, at the default strength.
const MINECART_SHADOW: (f32, f32) = (0.7, 1.0);
/// `AbstractMinecartRenderer.submit`'s per-axis offset scale.
const OFFSET_SCALE: f32 = 0.004;
/// The scale and base offset of the block inside the cart.
const DISPLAY_SCALE: f32 = 0.75;
const DISPLAY_BASE: i32 = 8;
/// `oldRender`'s lift onto the rails.
const RAIL_LIFT: f32 = 0.375;
/// `OminousItemSpawnerRenderer`'s `TICKS_SCALING` and `ROTATION_SPEED`.
const OMINOUS_GROW_TICKS: f32 = 50.0;
const OMINOUS_SPIN_DEGREES: f32 = 40.0;
/// `oldRender`'s slope scale: `atan(slope) * 73`.
const SLOPE_DEGREES: f64 = 73.0;

pub struct Frame<'a> {
    pub world_light: &'a WorldLight<'a>,
    pub camera: DVec3,
    /// Planes relative to `camera`.
    pub frustum: [[f32; 4]; 6],
    pub anchor: DVec3,
    pub orientation: Mat3,
    /// `Camera.yRot` and `xRot`.
    pub camera_rot: (f32, f32),
    pub partial: f32,
    /// `Entity.viewScale`.
    pub view_scale: f64,
    pub flames: super::flame::Flames,
    pub block_render: BlockRenderView<'a>,
    pub mesh_dispatcher: &'a MeshDispatcher,
    /// The glowing outline's colour for an entity, by its glowing flag and
    /// UUID.
    pub outline: &'a dyn Fn(bool, uuid::Uuid) -> Option<u32>,
}

pub fn build(
    store: &non_living::NonLivingStore,
    renderer: &mut Renderer,
    frame: &Frame<'_>,
) -> NonLivingRenders {
    let mut out = NonLivingRenders::default();
    for (_, e) in store.entities() {
        let position = e.lerped_position(frame.partial);
        push_entity(&mut out, renderer, frame, e, position, frame.partial, true);
    }
    // `ItemPickupParticle`: the state extracted at the pickup, partial 1.
    for pickup in store.pickups() {
        let position = pickup.position(frame.partial);
        push_entity(
            &mut out,
            renderer,
            frame,
            &pickup.entity,
            position,
            1.0,
            false,
        );
    }
    out
}

/// `live` is false for a pickup's frozen copy, which isn't culled, has no
/// outline, and keeps the light it had where it was picked up.
fn push_entity(
    out: &mut NonLivingRenders,
    renderer: &mut Renderer,
    frame: &Frame<'_>,
    e: &NonLivingEntity,
    position: Position,
    partial: f32,
    live: bool,
) {
    // Arrows and tridents cull with the entity models; a crystal with a beam
    // always draws (`EndCrystalRenderer.shouldRender`); a display culls by
    // its own box.
    if live
        && !is_arrow(e.kind)
        && e.beam_target.is_none()
        && e.display.is_none()
        && !should_render(frame, e, *position)
    {
        return;
    }
    let outline = if live {
        (frame.outline)(e.is_glowing(), e.uuid)
    } else {
        None
    };
    let light = || {
        let lit_at = if live { position } else { e.position };
        let eye = lit_at + DVec3::Y * f64::from(EntityDimensions::eye_height(e.kind));
        entity_light(frame.world_light, e.kind, eye, e.is_on_fire(), 0)
    };
    // `EntityRenderDispatcher.submit` draws the model and its flame at the
    // renderer's `getRenderOffset`, which only a minecart moves here.
    let render_position = if is_minecart(e.kind) {
        minecart_render_position(e, position, partial)
    } else {
        position
    };
    let relative = (*render_position - frame.anchor).as_vec3();
    // `EntityRenderDispatcher.submit`'s `submitFlame` for an entity it drew,
    // which every fireball is: `AbstractHurtingProjectile` sets itself alight
    // each tick.
    let flames = |out: &mut NonLivingRenders| {
        if super::flame::displays_fire(e.kind, e.is_on_fire()) {
            frame.flames.push(
                &mut out.quads,
                relative,
                EntityDimensions::of(e.kind),
                light(),
            );
        }
    };
    // TODO: a glowing painting's, orb's or dragon fireball's outline; the
    // custom geometry has no outline pass.
    if let Some(style) = non_living::thrown_item_style(e.kind) {
        // `ThrowableProjectile.shouldRenderAtSqrDistance`'s first two ticks,
        // and `Fireball`'s and `EyeOfEnder`'s copies of it, from the current
        // tick's position (`Entity.shouldRender`).
        if e.tick_count >= 2 || e.position.distance_squared(frame.camera) >= 12.25 {
            let pose = Mat4::from_translation(relative)
                * Mat4::from_scale(Vec3::splat(style.scale))
                * Mat4::from_mat3(frame.orientation);
            push_ground_item(out, renderer, e, pose, light(), outline);
            flames(out);
        }
        return;
    }
    flames(out);
    match e.kind {
        kind if is_arrow(kind) => out
            .entities
            .push(arrow(e, position, partial, outline, light())),
        // `LlamaSpitRenderer`: an arrow's turns, lifted.
        EntityKind::LlamaSpit => out.entities.push(EntityRenderInfo {
            body_transform: Some(llama_spit_body_transform(e.lerped_x_rot(partial))),
            ..arrow(e, position, partial, outline, light())
        }),
        // `WindChargeRenderer`: no turn, just the model's own spin.
        kind if is_wind_charge(kind) => out.entities.push(EntityRenderInfo {
            age_in_ticks: e.tick_count as f32 + partial,
            ..unturned(e, position, outline, light())
        }),
        EntityKind::EvokerFangs => {
            // `EvokerFangsRenderer.submit`: nothing until the bite starts.
            let bite_progress = e.bite_progress(partial);
            if bite_progress != 0.0 {
                out.entities.push(EntityRenderInfo {
                    position,
                    entity_kind: e.kind,
                    // `entity_matrix` turns by 180 - this: `90 - yRot`.
                    body_y_rot_deg: 90.0 + e.y_rot,
                    bite_progress,
                    outline_color: outline,
                    light: light(),
                    ..Default::default()
                });
            }
        }
        EntityKind::WitherSkull => out.entities.push(EntityRenderInfo {
            body_transform: Some(wither_skull_body_transform(
                e.lerped_y_rot(partial),
                e.lerped_x_rot(partial),
            )),
            variant_index: e.dangerous.into(),
            ..unturned(e, position, outline, light())
        }),
        EntityKind::DragonFireball => {
            out.quads
                .push(dragon_fireball(relative, frame.orientation, light()));
        }
        EntityKind::FireworkRocket => {
            // `FireworkRocketEntity.shouldRender`: never while boosting a
            // flyer.
            if e.attached_to.is_some() {
                return;
            }
            let mut pose = Mat4::from_translation(relative) * Mat4::from_mat3(frame.orientation);
            if e.shot_at_angle {
                pose *= Mat4::from_rotation_z(std::f32::consts::PI)
                    * Mat4::from_rotation_y(std::f32::consts::PI)
                    * Mat4::from_rotation_x(std::f32::consts::FRAC_PI_2);
            }
            push_ground_item(out, renderer, e, pose, light(), outline);
        }
        kind if is_item_frame(kind) => item_frame(out, renderer, e, relative, light(), outline),
        EntityKind::OminousItemSpawner => {
            ominous_item_spawner(out, renderer, e, relative, partial, outline);
        }
        _ if e.display.is_some() => {
            super::display::push(out, renderer, frame, e, position, partial, light(), outline);
        }
        EntityKind::Tnt => {
            tnt(out, renderer, frame, e, relative, partial, light(), outline);
            push_shadow(out, e, position, BLOCK_SHADOW);
        }
        kind if is_minecart(kind) => {
            minecart(
                out,
                renderer,
                frame,
                e,
                render_position,
                partial,
                light(),
                outline,
            );
            push_shadow(out, e, position, MINECART_SHADOW);
        }
        EntityKind::FallingBlock => {
            falling_block(out, frame, e, position);
            push_shadow(out, e, position, BLOCK_SHADOW);
        }
        // `CushionRenderer`: no shadow.
        EntityKind::Cushion => out.entities.push(EntityRenderInfo {
            body_transform: Some(crate::renderer::entity_model::cushion_body_transform(
                e.lerped_y_rot(partial),
            )),
            variant_index: e.color.into(),
            ..unturned(e, position, outline, light())
        }),
        // `LeashKnotRenderer`: no shadow.
        EntityKind::LeashKnot => out.entities.push(EntityRenderInfo {
            body_transform: Some(leash_knot_body_transform()),
            ..unturned(e, position, outline, light())
        }),
        EntityKind::LightningBolt => {
            if let Some(bolt) = &e.lightning {
                lightning::push(&mut out.quads, relative, bolt.seed);
            }
        }
        EntityKind::EndCrystal => {
            out.entities.push(EntityRenderInfo {
                outline_color: outline,
                light: light(),
                ..super::end_crystal::render_info(e, *position, partial)
            });
            push_shadow(out, e, position, BLOCK_SHADOW);
        }
        EntityKind::ShulkerBullet => {
            let age_in_ticks = e.tick_count as f32 + partial;
            let mut overlay_tints = [None; MAX_OVERLAYS];
            // `ShulkerBulletRenderer`'s glow colour, 0x26FFFFFF.
            overlay_tints[0] = Some([1.0, 1.0, 1.0, f32::from(0x26u8) / 255.0]);
            out.entities.push(EntityRenderInfo {
                body_transform: Some(
                    crate::renderer::entity_model::shulker_bullet_body_transform(
                        age_in_ticks,
                        e.lerped_y_rot(partial),
                        e.lerped_x_rot(partial),
                    ),
                ),
                age_in_ticks,
                overlay_tints,
                ..unturned(e, position, outline, light())
            });
        }
        EntityKind::ExperienceOrb => {
            out.quads
                .push(orb(e, relative, frame.orientation, partial, light()));
            push_shadow(out, e, position, ORB_SHADOW);
        }
        EntityKind::Painting => {
            if let Some(shape) = &e.painting {
                let front = CustomTexture::Painting(shape.asset_id.clone());
                let front = if renderer.has_custom_texture(&front) {
                    front
                } else {
                    CustomTexture::Missing
                };
                painting(&mut out.quads, frame.world_light, e, shape, front, relative);
            }
        }
        _ => {}
    }
}

/// `EntityRenderer.extractShadow`'s caster, `(radius, strength)`; an
/// invisible entity casts none.
pub(super) fn push_shadow(
    out: &mut NonLivingRenders,
    e: &NonLivingEntity,
    position: Position,
    (radius, strength): (f32, f32),
) {
    if !e.is_invisible() {
        out.shadows.push(ShadowCaster {
            position: *position,
            radius,
            strength,
            ..Default::default()
        });
    }
}

/// `EntityRenderer.shouldRender`: within the kind's
/// `shouldRenderAtSqrDistance` reach (at the default entity distance), and
/// its box, grown half a block, in the frustum.
fn should_render(frame: &Frame<'_>, e: &NonLivingEntity, position: DVec3) -> bool {
    let mut aabb = e
        .bounding_box()
        .unwrap_or_else(|| e.dimensions_box(position));
    // `AbstractMinecartRenderer.getBoundingBoxForCulling`.
    if is_minecart(e.kind)
        && e.minecart
            .display_state(e.kind, frame.block_render.block_state_table())
            .is_some()
    {
        // `AABB.expandTowards`: a negative offset grows it down.
        let rise = f64::from(e.minecart.display_offset as f32 * DISPLAY_SCALE / 16.0);
        if rise < 0.0 {
            aabb.min.y += rise;
        } else {
            aabb.max.y += rise;
        }
    }
    let size = (aabb.max - aabb.min).element_sum() / 3.0;
    let reach = render_reach(e.kind, size, frame.view_scale);
    if position.distance_squared(frame.camera) >= reach * reach {
        return false;
    }
    // `LightningBoltRenderer.affectedByCulling`.
    if e.kind == EntityKind::LightningBolt {
        return true;
    }
    // `FallingBlockRenderer.shouldRender`: not over the same block in place.
    if e.kind == EntityKind::FallingBlock {
        let cell = BlockPos::containing(*e.position);
        let placed = frame
            .world_light
            .chunks
            .get_block_state(cell.x, cell.y, cell.z);
        if falling_state(frame, e) == Some(placed) {
            return false;
        }
    }
    in_frustum(frame.camera, &frame.frustum, aabb.min, aabb.max)
}

/// `Entity.setViewScale`'s value at an effective render distance.
/// TODO: the Entity Distance option.
pub fn view_scale(render_distance: u32) -> f64 {
    (f64::from(render_distance) / 8.0).clamp(1.0, 2.5)
}

/// `shouldRenderAtSqrDistance`: how far off an entity of this kind and
/// average box `size` still draws.
/// TODO: only the bolt scales by `view_scale`; `ItemFrame` and
/// `Entity.shouldRenderAtSqrDistance`'s default should too.
fn render_reach(kind: EntityKind, size: f64, view_scale: f64) -> f64 {
    match kind {
        // `ItemFrame`'s fixed size 16, `FireworkRocketEntity`'s 64 blocks,
        // `ShulkerBullet`'s 128.
        kind if is_item_frame(kind) => 16.0 * 64.0,
        EntityKind::FireworkRocket => 64.0,
        EntityKind::ShulkerBullet => 128.0,
        // `LeashFenceKnotEntity.shouldRenderAtSqrDistance`.
        EntityKind::LeashKnot => 32.0,
        // `LightningBolt.shouldRenderAtSqrDistance`.
        EntityKind::LightningBolt => 64.0 * view_scale,
        // `ThrowableProjectile`, `AbstractHurtingProjectile`, `EyeOfEnder`.
        kind if non_living::thrown_item_style(kind).is_some() || is_hurting_projectile(kind) => {
            size * 4.0 * 64.0
        }
        _ => size * 64.0,
    }
}

/// `shouldRender`'s frustum test: the culling box from `min` to `max`,
/// grown by half a block, in view of `camera` and the planes relative to it.
pub(super) fn in_frustum(camera: DVec3, frustum: &[[f32; 4]; 6], min: DVec3, max: DVec3) -> bool {
    let corner = |at: DVec3| (at - camera).as_vec3().to_array();
    crate::renderer::chunk::occlusion_graph::aabb_in_frustum(
        &corner(min - 0.5),
        &corner(max + 0.5),
        frustum,
    )
}

/// `ArrowRenderer` and `ThrownTridentRenderer`: yaw - 90 about Y, then the
/// pitch about Z (the trident's a quarter turn further).
fn arrow(
    e: &NonLivingEntity,
    position: Position,
    partial: f32,
    outline_color: Option<u32>,
    light: LightLevels,
) -> EntityRenderInfo {
    let y_rot = e.lerped_y_rot(partial);
    let mut x_rot = e.lerped_x_rot(partial);
    if e.kind == EntityKind::Trident {
        x_rot += 90.0;
    }
    EntityRenderInfo {
        position,
        entity_kind: e.kind,
        // `entity_matrix` turns by 180 - body.
        body_y_rot_deg: 270.0 - y_rot,
        body_transform: Some(Mat4::from_rotation_z(x_rot.to_radians())),
        arrow_shake: e.shake_time as f32 - partial,
        // `TippableArrowRenderer`: a colour above 0 is tipped.
        variant_index: u32::from(e.kind == EntityKind::Arrow && e.arrow_color > 0),
        outline_color,
        light,
        ..Default::default()
    }
}

/// A model whose renderer doesn't turn it by the entity's yaw.
fn unturned(
    e: &NonLivingEntity,
    position: Position,
    outline_color: Option<u32>,
    light: LightLevels,
) -> EntityRenderInfo {
    EntityRenderInfo {
        position,
        entity_kind: e.kind,
        // `entity_matrix` turns by 180 minus this.
        body_y_rot_deg: 180.0,
        outline_color,
        light,
        ..Default::default()
    }
}

/// `DragonFireballRenderer.submit`.
fn dragon_fireball(relative: Vec3, orientation: Mat3, light: LightLevels) -> CustomQuad {
    CustomQuad {
        texture: CustomTexture::DragonFireball,
        render: CustomRender::CutoutNoCull,
        corners: billboard(
            relative,
            orientation,
            2.0,
            [0.0, 0.0, 1.0, 1.0],
            [255; 4],
            light,
        ),
    }
}

/// A camera-facing square `size` wide, its bottom a quarter of that below
/// `origin`, showing `[u0, v0, u1, v1]`. As in vanilla its normal is the
/// camera's up, not its face normal.
fn billboard(
    origin: Vec3,
    orientation: Mat3,
    size: f32,
    [u0, v0, u1, v1]: [f32; 4],
    color: [u8; 4],
    light: LightLevels,
) -> [CustomVertex; 4] {
    let normal = pack_normal(orientation * Vec3::Y);
    [
        (-0.5, -0.25, u0, v1),
        (0.5, -0.25, u1, v1),
        (0.5, 0.75, u1, v0),
        (-0.5, 0.75, u0, v0),
    ]
    .map(|(x, y, u, v)| CustomVertex {
        position: (origin + orientation * Vec3::new(x, y, 0.0) * size).into(),
        uv: [u, v],
        color,
        normal,
        light: light.lane(),
    })
}

/// An item submitted under `ItemDisplayContext.GROUND` after `pose`.
fn push_ground_item(
    out: &mut NonLivingRenders,
    renderer: &mut Renderer,
    e: &NonLivingEntity,
    pose: Mat4,
    light: LightLevels,
    outline_color: Option<u32>,
) {
    let Some(stack) = &e.item else {
        return;
    };
    let Some((model, tints, _)) = renderer.item_context_draw(stack, DisplayContext::Ground) else {
        return;
    };
    let ground = super::in_game::dropped_item_geometry(renderer, &model).0;
    out.items.push(ItemRenderInfo {
        item_name: model,
        outline_color,
        tints,
        model_matrix: pose * ground,
        light,
        overlay: NO_OVERLAY,
    });
}

/// `OminousItemSpawnerRenderer`: the item spinning full-bright, growing in
/// over its first ticks.
fn ominous_item_spawner(
    out: &mut NonLivingRenders,
    renderer: &mut Renderer,
    e: &NonLivingEntity,
    relative: Vec3,
    partial: f32,
    outline_color: Option<u32>,
) {
    let Some(stack) = &e.item else {
        return;
    };
    let age = e.tick_count as f32 + partial;
    let pose = Mat4::from_translation(relative)
        * Mat4::from_scale(Vec3::splat((age / OMINOUS_GROW_TICKS).min(1.0)))
        * Mat4::from_rotation_y((age * OMINOUS_SPIN_DEGREES % 360.0).to_radians());
    super::in_game::push_stack_cluster(
        &mut out.items,
        renderer,
        stack,
        pose,
        LightLevels::FULL_BRIGHT,
        outline_color,
    );
}

/// `AbstractMinecartRenderer.submit`'s jitter: three bits of the id's seed
/// a step each, so carts sharing a rail don't z-fight.
fn offset_jitter(id: i32) -> Vec3 {
    let seed = i64::from(id).wrapping_mul(493_286_711);
    let seed = seed
        .wrapping_mul(seed)
        .wrapping_mul(4_392_167_121)
        .wrapping_add(seed.wrapping_mul(98_761));
    let axis = |shift: u32| (((seed >> shift) & 7) as f32 + 0.5) / 8.0 - 0.5;
    Vec3::new(axis(16), axis(20), axis(24)) * OFFSET_SCALE
}

/// `AbstractMinecartRenderer.oldRender`: the cart snapped onto the rail
/// under it and turned along it.
fn old_render_pose(
    frame: &Frame<'_>,
    e: &NonLivingEntity,
    position: Position,
    partial: f32,
) -> Mat4 {
    let table = frame.block_render.block_state_table();
    let mut y_rot = e.lerped_y_rot(partial);
    let mut x_rot = e.lerped_x_rot(partial);
    let mut pose = Mat4::IDENTITY;
    if let Some(rails) = rail_points(frame.world_light.chunks, table, *position) {
        let lift = DVec3::new(
            rails.on_rail.x - position.x,
            (rails.front.y + rails.back.y) / 2.0 - position.y,
            rails.on_rail.z - position.z,
        );
        pose *= Mat4::from_translation(lift.as_vec3());
        let direction = rails.back - rails.front;
        if direction.length() != 0.0 {
            let direction = direction.normalize();
            y_rot = direction.z.atan2(direction.x).to_degrees() as f32;
            x_rot = (direction.y.atan() * SLOPE_DEGREES) as f32;
        }
    }
    pose * Mat4::from_translation(Vec3::new(0.0, RAIL_LIFT, 0.0))
        * Mat4::from_rotation_y((180.0 - y_rot).to_radians())
        * Mat4::from_rotation_z((-x_rot).to_radians())
}

/// `AbstractMinecartRenderer.getRenderOffset`: a cart under the new
/// behaviour is drawn where its steps lerp it to.
fn minecart_render_position(e: &NonLivingEntity, position: Position, partial: f32) -> Position {
    match e.minecart.lerp.as_ref().filter(|lerp| lerp.has_lerp()) {
        Some(lerp) => Position::from(lerp.at(partial).position),
        None => position,
    }
}

/// `AbstractMinecartRenderer.submit`: the cart on its rails (or, under the
/// new behaviour, where its steps put it), wobbling when hurt, with its block
/// inside; a TNT cart's block swells and flashes (`TntMinecartRenderer`).
#[allow(clippy::too_many_arguments)]
fn minecart(
    out: &mut NonLivingRenders,
    renderer: &mut Renderer,
    frame: &Frame<'_>,
    e: &NonLivingEntity,
    position: Position,
    partial: f32,
    light: LightLevels,
    outline_color: Option<u32>,
) {
    let table = frame.block_render.block_state_table();
    let mut pose = Mat4::from_translation(offset_jitter(e.id));
    if let Some(lerp) = &e.minecart.lerp {
        // `newRender`.
        let (y_rot, x_rot) = if lerp.has_lerp() {
            let cart = lerp.at(partial);
            (cart.y_rot, cart.x_rot)
        } else {
            (e.y_rot, e.x_rot)
        };
        pose *= Mat4::from_rotation_y(y_rot.to_radians())
            * Mat4::from_rotation_z((-x_rot).to_radians())
            * Mat4::from_translation(Vec3::new(0.0, RAIL_LIFT, 0.0));
    } else {
        pose *= old_render_pose(frame, e, position, partial);
    }
    pose *= Mat4::from_rotation_x(e.minecart.hurt.wobble_degrees(partial).to_radians());
    let relative = (*position - frame.anchor).as_vec3();
    out.entities.push(EntityRenderInfo {
        body_transform: Some(crate::renderer::entity_model::minecart_body_transform(pose)),
        ..unturned(e, position, outline_color, light)
    });
    let Some(state) = e.minecart.display_state(e.kind, table) else {
        return;
    };
    let Some(block) = renderer.block_model(frame.block_render, state) else {
        return;
    };
    let mut block_pose = Mat4::from_translation(relative)
        * pose
        * Mat4::from_scale(Vec3::splat(DISPLAY_SCALE))
        * Mat4::from_translation(Vec3::new(
            -0.5,
            (e.minecart.display_offset - DISPLAY_BASE) as f32 / 16.0,
            0.5,
        ))
        * Mat4::from_rotation_y(90.0f32.to_radians());
    let mut overlay = NO_OVERLAY;
    // `TntMinecartRenderer`.
    if e.kind == EntityKind::TntMinecart {
        let fuse = if e.fuse > -1 {
            e.fuse as f32 - partial + 1.0
        } else {
            -1.0
        };
        if fuse > -1.0 && fuse < 10.0 {
            let swell = tnt_swell_amount(fuse);
            block_pose *= Mat4::from_translation(Vec3::new(-swell * 0.5, 0.0, -swell * 0.5))
                * Mat4::from_scale(Vec3::splat(1.0 + swell));
        }
        overlay = tnt_overlay(fuse);
    }
    out.items
        .push(block.submit(block_pose, light, overlay, outline_color));
}

/// `TntRenderer.submit`: the block, swelling over the fuse's last 10 ticks
/// and flashing white for every other 5.
#[allow(clippy::too_many_arguments)]
fn tnt(
    out: &mut NonLivingRenders,
    renderer: &mut Renderer,
    frame: &Frame<'_>,
    e: &NonLivingEntity,
    relative: Vec3,
    partial: f32,
    light: LightLevels,
    outline_color: Option<u32>,
) {
    let table = frame.block_render.block_state_table();
    // `PrimedTnt.DEFAULT_BLOCK_STATE`: TNT's default state.
    let state = e
        .block_state
        .and_then(|id| table.try_state(id))
        .or_else(|| table.state_with("tnt", &[("unstable", "false")]));
    let Some(block) = state.and_then(|state| renderer.block_model(frame.block_render, state))
    else {
        return;
    };
    let fuse = e.fuse as f32 - partial + 1.0;
    let mut pose = Mat4::from_translation(relative + Vec3::new(0.0, 0.5, 0.0));
    if fuse < 10.0 {
        pose *= Mat4::from_scale(Vec3::splat(1.0 + tnt_swell_amount(fuse)));
    }
    pose *= Mat4::from_rotation_y((-90.0f32).to_radians())
        * Mat4::from_translation(Vec3::new(-0.5, -0.5, 0.5))
        * Mat4::from_rotation_y(90.0f32.to_radians());
    out.items
        .push(block.submit(pose, light, tnt_overlay(fuse), outline_color));
}

/// The state a falling block shows, if valid.
fn falling_state(frame: &Frame<'_>, e: &NonLivingEntity) -> Option<pomme_block::BlockState> {
    let table = frame.block_render.block_state_table();
    e.block_state.and_then(|id| table.try_state(id))
}

/// `FallingBlockRenderer.submit`: the block meshed as a moving block, lit
/// from the cell at its top and picking its model from where it started
/// (`extractRenderState`).
// TODO: a glowing one's outline; moving blocks have no outline pass.
fn falling_block(
    out: &mut NonLivingRenders,
    frame: &Frame<'_>,
    e: &NonLivingEntity,
    position: Position,
) {
    let table = frame.block_render.block_state_table();
    let Some(state) = falling_state(frame, e) else {
        return;
    };
    if table.block_state_data(state).is_invisible() {
        return;
    }
    let height = f64::from(EntityDimensions::of(e.kind).height);
    let cell = BlockPos::containing(*e.position + DVec3::Y * height);
    let base = (*position + DVec3::new(-0.5, 0.0, -0.5) - cell.corner()).as_vec3();
    let start = e.start_pos;
    let origin = [cell.x, cell.y, cell.z];
    out.moving_blocks.push(MovingBlockRender {
        origin,
        mesh: frame.mesh_dispatcher.mesh_moving_block(
            frame.world_light.chunks,
            state,
            origin,
            [start.x, start.y, start.z],
            base.to_array(),
        ),
    });
}

/// `TntRenderer.getSwellAmount`.
pub fn tnt_swell_amount(fuse: f32) -> f32 {
    let g = (1.0 - fuse / 10.0).clamp(0.0, 1.0);
    let g = g * g;
    let g = g * g;
    g * 0.3
}

/// `TntRenderer.isLit`.
fn tnt_is_lit(fuse: f32) -> bool {
    fuse >= 0.0 && (fuse / 5.0) as i32 % 2 == 0
}

/// `TntMinecartRenderer.submitWhiteSolidBlock`'s overlay: white while lit.
fn tnt_overlay(fuse: f32) -> [f32; 4] {
    if tnt_is_lit(fuse) {
        white_overlay(1.0)
    } else {
        NO_OVERLAY
    }
}

/// `ItemFrameRenderer.submit`: the frame model against the wall, then the
/// item (a map draws as its item too: pomme keeps no map data).
// TODO: maps in frames (`MapRenderer`, the `map=true` frame model and the
// 1x1 box) once the client keeps `MapItemSavedData`.
fn item_frame(
    out: &mut NonLivingRenders,
    renderer: &mut Renderer,
    e: &NonLivingEntity,
    relative: Vec3,
    light: LightLevels,
    outline_color: Option<u32>,
) {
    let glow = e.kind == EntityKind::GlowItemFrame;
    // The render offset `getRenderOffset` adds is cancelled before the frame.
    // Its turns are the frame's own rotation (`ItemFrame.setDirection`).
    let pose = Mat4::from_translation(relative + e.direction.step().as_vec3() * 0.46875)
        * Mat4::from_rotation_x(e.x_rot.to_radians())
        * Mat4::from_rotation_y((180.0 - e.y_rot).to_radians());
    if !e.is_invisible() {
        let frame = renderer.item_frame_model(glow);
        let corner = Mat4::from_translation(Vec3::splat(-0.5));
        out.items
            .push(frame.submit(pose * corner, light, NO_OVERLAY, outline_color));
    }
    let Some(stack) = &e.item else {
        return;
    };
    let depth = if e.is_invisible() { 0.5 } else { 0.4375 };
    let Some((model, tints, fixed)) = renderer.item_context_draw(stack, DisplayContext::Fixed)
    else {
        return;
    };
    out.items.push(ItemRenderInfo {
        item_name: model,
        outline_color,
        tints,
        model_matrix: pose
            * Mat4::from_translation(Vec3::new(0.0, 0.0, depth))
            * Mat4::from_rotation_z((e.frame_rotation as f32 * 45.0).to_radians())
            * Mat4::from_scale(Vec3::splat(0.5))
            * fixed,
        light: if glow {
            LightLevels::FULL_BRIGHT
        } else {
            light
        },
        overlay: NO_OVERLAY,
    });
}

/// `ExperienceOrbRenderer.submit`: one camera-facing quad from the 4x4 icon
/// sheet, its red and blue pulsing with age.
fn orb(
    e: &NonLivingEntity,
    relative: Vec3,
    orientation: Mat3,
    partial: f32,
    light: LightLevels,
) -> CustomQuad {
    let icon = e.xp_icon();
    let u0 = (icon % 4 * 16) as f32 / 64.0;
    let u1 = (icon % 4 * 16 + 16) as f32 / 64.0;
    let v0 = (icon / 4 * 16) as f32 / 64.0;
    let v1 = (icon / 4 * 16 + 16) as f32 / 64.0;
    let age = e.tick_count as f32 + partial;
    let rr = age / 2.0;
    let red = (((rr.sin() + 1.0) * 0.5) * 255.0) as u8;
    let blue = (((rr + 4.188_790_3).sin() + 1.0) * 0.1 * 255.0) as u8;
    CustomQuad {
        texture: CustomTexture::ExperienceOrb,
        render: CustomRender::Translucent,
        corners: billboard(
            relative + Vec3::Y * 0.1,
            orientation,
            0.3,
            [u0, v0, u1, v1],
            [red, 255, blue, 128],
            light,
        ),
    }
}

/// `PaintingRenderer`: per block of the painting, its front and back, and
/// the edge strips on the outer blocks, each lit from the block it covers.
fn painting(
    quads: &mut Vec<CustomQuad>,
    world_light: &WorldLight<'_>,
    e: &NonLivingEntity,
    shape: &PaintingShape,
    front: CustomTexture,
    relative: Vec3,
) {
    let (width, height) = (shape.width.max(1), shape.height.max(1));
    let rotation = Mat3::from_rotation_y((180.0 - e.y_rot).to_radians());
    let pose = Mat4::from_translation(relative) * Mat4::from_mat3(rotation);
    let along = e.direction.counter_clockwise().step();
    let light_at = |segment_x: i32, segment_y: i32| {
        // `extractRenderState`'s sample: the block each segment covers, to
        // the painting's right as it faces out.
        let offset_x = segment_x as f64 - width as f64 / 2.0 + 0.5;
        let offset_y = segment_y as f64 - height as f64 / 2.0 + 0.5;
        let at = *e.position - along * offset_x + DVec3::Y * offset_y;
        block_lighter::light_coords(world_light, at.floor().as_ivec3().to_array()).lane()
    };
    const EDGE: f32 = 0.03125;
    // The edges take a one-texel strip of the back sprite.
    const STRIP: f32 = 0.0625;
    let back = CustomTexture::PaintingBack;
    let offset_x = -width as f32 / 2.0;
    let offset_y = -height as f32 / 2.0;
    let (du, dv) = (1.0 / width as f64, 1.0 / height as f64);
    for segment_x in 0..width {
        for segment_y in 0..height {
            let x0 = offset_x + (segment_x + 1) as f32;
            let x1 = offset_x + segment_x as f32;
            let y0 = offset_y + (segment_y + 1) as f32;
            let y1 = offset_y + segment_y as f32;
            let light = light_at(segment_x, segment_y);
            let vertex = |x: f32, y: f32, u: f32, v: f32, z: f32, normal: Vec3| CustomVertex {
                position: pose.transform_point3(Vec3::new(x, y, z)).into(),
                uv: [u, v],
                color: [255; 4],
                normal: pack_normal(rotation * normal),
                light,
            };
            let quad = |texture: &CustomTexture, corners| CustomQuad {
                texture: texture.clone(),
                render: CustomRender::Solid,
                corners,
            };
            let front_u0 = (du * (width - segment_x) as f64) as f32;
            let front_u1 = (du * (width - (segment_x + 1)) as f64) as f32;
            let front_v0 = (dv * (height - segment_y) as f64) as f32;
            let front_v1 = (dv * (height - (segment_y + 1)) as f64) as f32;
            quads.push(quad(
                &front,
                [
                    vertex(x0, y1, front_u1, front_v0, -EDGE, Vec3::NEG_Z),
                    vertex(x1, y1, front_u0, front_v0, -EDGE, Vec3::NEG_Z),
                    vertex(x1, y0, front_u0, front_v1, -EDGE, Vec3::NEG_Z),
                    vertex(x0, y0, front_u1, front_v1, -EDGE, Vec3::NEG_Z),
                ],
            ));
            quads.push(quad(
                &back,
                [
                    vertex(x0, y0, 1.0, 0.0, EDGE, Vec3::Z),
                    vertex(x1, y0, 0.0, 0.0, EDGE, Vec3::Z),
                    vertex(x1, y1, 0.0, 1.0, EDGE, Vec3::Z),
                    vertex(x0, y1, 1.0, 1.0, EDGE, Vec3::Z),
                ],
            ));
            if segment_y == height - 1 {
                quads.push(quad(
                    &back,
                    [
                        vertex(x0, y0, 0.0, 0.0, -EDGE, Vec3::Y),
                        vertex(x1, y0, 1.0, 0.0, -EDGE, Vec3::Y),
                        vertex(x1, y0, 1.0, STRIP, EDGE, Vec3::Y),
                        vertex(x0, y0, 0.0, STRIP, EDGE, Vec3::Y),
                    ],
                ));
            }
            if segment_y == 0 {
                quads.push(quad(
                    &back,
                    [
                        vertex(x0, y1, 0.0, 0.0, EDGE, Vec3::NEG_Y),
                        vertex(x1, y1, 1.0, 0.0, EDGE, Vec3::NEG_Y),
                        vertex(x1, y1, 1.0, STRIP, -EDGE, Vec3::NEG_Y),
                        vertex(x0, y1, 0.0, STRIP, -EDGE, Vec3::NEG_Y),
                    ],
                ));
            }
            if segment_x == width - 1 {
                quads.push(quad(
                    &back,
                    [
                        vertex(x0, y0, STRIP, 0.0, EDGE, Vec3::NEG_X),
                        vertex(x0, y1, STRIP, 1.0, EDGE, Vec3::NEG_X),
                        vertex(x0, y1, 0.0, 1.0, -EDGE, Vec3::NEG_X),
                        vertex(x0, y0, 0.0, 0.0, -EDGE, Vec3::NEG_X),
                    ],
                ));
            }
            if segment_x == 0 {
                quads.push(quad(
                    &back,
                    [
                        vertex(x1, y0, STRIP, 0.0, -EDGE, Vec3::X),
                        vertex(x1, y1, STRIP, 1.0, -EDGE, Vec3::X),
                        vertex(x1, y1, 0.0, 1.0, EDGE, Vec3::X),
                        vertex(x1, y0, 0.0, 0.0, EDGE, Vec3::X),
                    ],
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shulker bullet draws out to 128 blocks, not the 20 its size gives.
    #[test]
    fn a_shulker_bullet_draws_out_to_128_blocks() {
        assert_eq!(render_reach(EntityKind::ShulkerBullet, 0.3125, 1.0), 128.0);
        assert_eq!(render_reach(EntityKind::EndCrystal, 0.3125, 1.0), 20.0);
    }

    #[test]
    fn a_lightning_bolt_draws_further_at_higher_render_distances() {
        let reach = |chunks| render_reach(EntityKind::LightningBolt, 0.0, view_scale(chunks));
        assert_eq!(
            [4, 8, 12, 20, 32].map(reach),
            [64.0, 64.0, 96.0, 160.0, 160.0]
        );
    }

    #[test]
    fn lit_tnt_swells_over_its_last_ten_ticks() {
        assert_eq!(tnt_swell_amount(10.0), 0.0);
        assert_eq!(tnt_swell_amount(5.0), 0.5 * 0.5 * 0.5 * 0.5 * 0.3);
        assert!((tnt_swell_amount(0.0) - 0.3).abs() < 1e-6);
    }

    #[test]
    fn lit_tnt_flashes_white_for_every_other_five_ticks() {
        let lit: Vec<bool> = [0.0, 4.9, 5.0, 9.9, 10.0, 80.0]
            .into_iter()
            .map(tnt_is_lit)
            .collect();
        assert_eq!(lit, [true, true, false, false, true, true]);
        assert!(!tnt_is_lit(-0.5));
    }

    #[test]
    fn a_dragon_fireball_spans_two_blocks_from_half_a_block_down() {
        let quad = dragon_fireball(
            Vec3::new(1.0, 2.0, 3.0),
            Mat3::IDENTITY,
            LightLevels::FULL_BRIGHT,
        );
        assert_eq!(quad.corners[0].position, [0.0, 1.5, 3.0]);
        assert_eq!(quad.corners[2].position, [2.0, 3.5, 3.0]);
        assert_eq!(quad.corners[0].uv, [0.0, 1.0]);
        assert_eq!(quad.corners[2].uv, [1.0, 0.0]);
    }

    /// The orb's sheet cells: column `icon % 4`, row `icon / 4`.
    #[test]
    fn orb_uvs_pick_the_icon_cell() {
        let mut store = non_living::NonLivingStore::new();
        store.spawn(
            1,
            EntityKind::ExperienceOrb,
            uuid::Uuid::nil(),
            Position::new(0.0, 0.0, 0.0),
            DVec3::ZERO,
            0.0,
            0.0,
            0,
        );
        // 37 xp is icon 4: column 0, row 1.
        store.apply_entity_data(1, 8, crate::entity::MetaValue::Int(37));
        let quad = orb(
            store.get(1).unwrap(),
            Vec3::ZERO,
            Mat3::IDENTITY,
            0.0,
            LightLevels::FULL_BRIGHT,
        );
        assert_eq!(quad.corners[0].uv, [0.0, 0.5]);
        assert_eq!(quad.corners[2].uv, [0.25, 0.25]);
        // Age 0: red at its midpoint, blue near its trough, alpha half.
        assert_eq!(quad.corners[0].color, [127, 255, 3, 128]);
    }
}
