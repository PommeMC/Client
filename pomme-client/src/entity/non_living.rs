//! The entities that aren't living and that the client draws itself:
//! arrows and tridents, thrown items, fireworks, experience orbs, paintings
//! and item frames. Item entities keep their own store
//! ([`super::ItemEntityStore`]), and boats ride the living one.
//!
//! Projectiles and orbs simulate their movement client-side between server
//! updates, as vanilla's `MoveSimulationType.SERVER_AND_CLIENT` entities do;
//! the hanging ones don't move at all.

use std::collections::HashMap;

use glam::DVec3;
use pomme_item::ItemStackData;
use pomme_protocol::entity::MinecartStep;
use pomme_registry::builtin::{EntityKind, ItemKind};
use pomme_registry::tags;

use super::MetaValue;
use super::components::Position;
use super::dimensions::EntityDimensions;
use super::minecart::{MinecartState, PRIME_FUSE_EVENT, PRIMED_FUSE, is_minecart, is_on_rails};
use super::minecart_lerp::MinecartLerp;
use crate::particle::{ServerParticleKind, next_gaussian};
use crate::physics::aabb::Aabb;
use crate::physics::block_shape::CollisionContext;
use crate::physics::collision::{CollisionWorld, resolve_collision};
use crate::physics::movement::mth_equal;
use crate::position::BlockPos;
pub use crate::world::block::model::Direction;
use crate::world::block::{BlockStateTable, BlockTags};
use crate::world::chunk::ChunkStore;

/// A resolved painting variant: its size in blocks and its sprite.
#[derive(Clone, Debug, PartialEq)]
pub struct PaintingShape {
    pub width: i32,
    pub height: i32,
    /// `PaintingVariant.assetId`, e.g. `minecraft:kebab`.
    pub asset_id: String,
}

/// How [`ThrownItemRenderer`] is built for a kind (`EntityRenderers`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThrownItemStyle {
    pub scale: f32,
    pub full_bright: bool,
}

/// The kinds `ThrownItemRenderer` draws, with their constructor arguments.
pub fn thrown_item_style(kind: EntityKind) -> Option<ThrownItemStyle> {
    let style = |scale, full_bright| Some(ThrownItemStyle { scale, full_bright });
    match kind {
        EntityKind::Egg
        | EntityKind::EnderPearl
        | EntityKind::ExperienceBottle
        | EntityKind::LingeringPotion
        | EntityKind::Snowball
        | EntityKind::SplashPotion => style(1.0, false),
        EntityKind::EyeOfEnder => style(1.0, true),
        EntityKind::Fireball => style(3.0, true),
        EntityKind::SmallFireball => style(0.75, true),
        _ => None,
    }
}

/// The item a thrown entity shows until its `DATA_ITEM_STACK` arrives: each
/// class's `getDefaultItem`.
fn default_item(kind: EntityKind) -> Option<ItemKind> {
    Some(match kind {
        EntityKind::Snowball => ItemKind::Snowball,
        EntityKind::Egg => ItemKind::Egg,
        EntityKind::EnderPearl => ItemKind::EnderPearl,
        EntityKind::ExperienceBottle => ItemKind::ExperienceBottle,
        EntityKind::SplashPotion => ItemKind::SplashPotion,
        EntityKind::LingeringPotion => ItemKind::LingeringPotion,
        EntityKind::EyeOfEnder => ItemKind::EnderEye,
        EntityKind::Fireball | EntityKind::SmallFireball => ItemKind::FireCharge,
        EntityKind::FireworkRocket => ItemKind::FireworkRocket,
        _ => return None,
    })
}

/// `AbstractHurtingProjectile`'s subclasses this store tracks.
pub fn is_hurting_projectile(kind: EntityKind) -> bool {
    matches!(
        kind,
        EntityKind::Fireball
            | EntityKind::SmallFireball
            | EntityKind::WitherSkull
            | EntityKind::DragonFireball
    ) || is_wind_charge(kind)
}

pub fn is_arrow(kind: EntityKind) -> bool {
    matches!(
        kind,
        EntityKind::Arrow | EntityKind::SpectralArrow | EntityKind::Trident
    )
}

/// `AbstractWindCharge`: the player's charge and the breeze's.
pub fn is_wind_charge(kind: EntityKind) -> bool {
    matches!(kind, EntityKind::WindCharge | EntityKind::BreezeWindCharge)
}

pub fn is_item_frame(kind: EntityKind) -> bool {
    matches!(kind, EntityKind::ItemFrame | EntityKind::GlowItemFrame)
}

/// Whether this store tracks `kind`.
pub fn is_non_living(kind: EntityKind) -> bool {
    is_arrow(kind)
        || thrown_item_style(kind).is_some()
        || is_hurting_projectile(kind)
        || is_item_frame(kind)
        || matches!(
            kind,
            EntityKind::FireworkRocket
                | EntityKind::LlamaSpit
                | EntityKind::EvokerFangs
                | EntityKind::ExperienceOrb
                | EntityKind::Painting
                | EntityKind::Tnt
                | EntityKind::FallingBlock
                | EntityKind::EndCrystal
                | EntityKind::Interaction
                | EntityKind::Cushion
                | EntityKind::LeashKnot
                | EntityKind::LightningBolt
                | EntityKind::ShulkerBullet
                | EntityKind::OminousItemSpawner
        )
        || is_minecart(kind)
        || super::display::is_display(kind)
}

/// `AbstractWindCharge.makeBoundingBox`' drop of the box below its position.
const WIND_CHARGE_BOX_DROP: f64 = -0.15f32 as f64;
/// `MinecartFurnace.tick`'s `LARGE_SMOKE` height.
const FURNACE_SMOKE_HEIGHT: f64 = 0.8;
/// `MinecartTNT.tick`'s `SMOKE` height.
const TNT_SMOKE_HEIGHT: f64 = 0.5;
/// `LeashFenceKnotEntity.OFFSET_Y`: how far above its block's bottom a knot
/// sits.
const KNOT_OFFSET_Y: f64 = 0.375;
/// `LightningBolt.START_LIFE`.
const LIGHTNING_START_LIFE: i32 = 2;
/// `AbstractArrow.SHAKE_TIME`.
const SHAKE_TIME: i32 = 7;
/// `AbstractArrow.ID_FLAGS`' crit and no-physics bits.
const FLAG_CRIT: u8 = 1;
const FLAG_NO_PHYSICS: u8 = 2;
/// How far `OminousItemSpawner.addParticles` scatters its particles' starts.
const OMINOUS_SPAWN_SPREAD: f64 = 0.4;
/// `LlamaSpit.getDefaultGravity`.
const LLAMA_SPIT_GRAVITY: f64 = 0.06;
/// `EvokerFangs.lifeTicks`' start and the `LIFE_OFFSET` its animation
/// counts down to.
const FANGS_LIFE_TICKS: i32 = 22;
const FANGS_LIFE_OFFSET: i32 = 2;
/// `EvokerFangs.ATTACK_TRIGGER_TICKS`: the life left when it throws crits.
const FANGS_ATTACK_TRIGGER_TICKS: i32 = 14;
/// `EvokerFangs.ATTACK_DURATION`.
const FANGS_ATTACK_DURATION: f32 = 20.0;
const FANGS_CRITS: usize = 12;
/// `LinearInterpolationHandler`'s default step count.
const INTERPOLATION_STEPS: u32 = 3;
/// `ItemPickupParticle.LIFE_TIME`.
const PICKUP_LIFE: u32 = 3;

#[derive(Clone)]
pub struct NonLivingEntity {
    pub id: i32,
    pub kind: EntityKind,
    pub uuid: uuid::Uuid,
    pub position: Position,
    pub prev_position: Position,
    /// `Entity.getPositionCodec`'s base: the last position the server sent,
    /// which its move deltas are relative to.
    server_pos: DVec3,
    pub velocity: DVec3,
    pub y_rot: f32,
    pub x_rot: f32,
    pub prev_y_rot: f32,
    pub prev_x_rot: f32,
    /// `Entity.tickCount`.
    pub tick_count: u32,
    /// `Projectile.getOwner`: the add-entity packet's data, kept only when
    /// that entity was loaded at spawn (`recreateFromPacket`).
    owner: Option<i32>,
    /// `Entity.DATA_SHARED_FLAGS_ID`.
    pub shared_flags: u8,
    no_gravity: bool,
    on_ground: bool,
    /// `Entity.verticalCollision` and `verticalCollisionBelow`.
    vertical_collision: bool,
    vertical_collision_below: bool,
    /// `Entity.wasTouchingWater`, as the last tick's end left it.
    in_water: bool,
    horizontal_collision: bool,
    first_tick: bool,
    /// The item it shows: a thrown item's or firework's stack, what an item
    /// frame holds, or what an ominous item spawner is about to drop.
    pub item: Option<ItemStackData>,
    // Arrows and tridents.
    arrow_flags: u8,
    pub in_ground: bool,
    /// `AbstractArrow.shakeTime`.
    pub shake_time: i32,
    /// `AbstractArrow.inGroundTime`.
    in_ground_time: u32,
    /// `ThrownTrident.dealtDamage`, as far as the client sets it.
    dealt_damage: bool,
    /// `Projectile.leftOwner`: it has cleared its owner's vehicle and riders.
    left_owner: bool,
    /// `AbstractArrow.PIERCE_LEVEL` and the ids it has pierced
    /// (`piercingIgnoreEntityIds`).
    pierce_level: u8,
    pierced: Vec<i32>,
    /// `Arrow.ID_EFFECT_COLOR`.
    pub arrow_color: i32,
    pub trident_loyalty: u8,
    /// `EvokerFangs.clientSideAttackStarted`.
    fangs_attacking: bool,
    /// `EvokerFangs.lifeTicks`.
    fangs_life_ticks: i32,
    /// `WitherSkull.DATA_DANGEROUS`.
    pub dangerous: bool,
    // Fireworks.
    /// `FireworkRocketEntity.DATA_ATTACHED_TO_TARGET`: the entity it boosts.
    pub attached_to: Option<i32>,
    pub shot_at_angle: bool,
    // Experience orbs.
    pub xp_value: i32,
    /// `ExperienceOrb.followingPlayer`'s id.
    following_player: Option<i32>,
    /// `LinearInterpolationHandler.interpolationData`, while active.
    interpolation: Option<Interpolation>,
    // Minecarts.
    pub minecart: MinecartState,
    // Paintings and item frames.
    block_pos: BlockPos,
    pub direction: Direction,
    pub painting: Option<PaintingShape>,
    /// `ItemFrame.DATA_ROTATION`, 0..7.
    pub frame_rotation: i32,
    // Lit TNT and falling blocks.
    /// `PrimedTnt.DATA_FUSE_ID`, in ticks.
    pub fuse: i32,
    /// The state id it shows: `PrimedTnt.DATA_BLOCK_STATE_ID` (`None` for
    /// its default, TNT's own) or a falling block's spawn data.
    pub block_state: Option<u32>,
    /// `FallingBlockEntity.getStartPos`: where it spawned.
    pub start_pos: BlockPos,
    // End crystals.
    /// `EndCrystal.time`, from a random start.
    pub crystal_time: i32,
    /// `EndCrystal.DATA_BEAM_TARGET`.
    pub beam_target: Option<BlockPos>,
    /// `EndCrystal.DATA_SHOW_BOTTOM`.
    pub shows_bottom: bool,
    /// A display entity's data and render state.
    pub display: Option<Box<super::display::DisplayState>>,
    /// `Interaction.DATA_WIDTH_ID` and `DATA_HEIGHT_ID`.
    pub interaction_size: (f32, f32),
    /// `Interaction.DATA_RESPONSE_ID`.
    pub interaction_response: bool,
    /// Whether a width, height or pose has arrived, whose
    /// `refreshDimensions` takes its size into the interaction's
    /// `dimensions`; until then they stay its type's 0 by 0.
    interaction_resized: bool,
    /// `Cushion.DATA_COLOR`: a `DyeColor` id.
    pub color: u8,
    pub lightning: Option<LightningState>,
}

/// What `LightningBolt` keeps on the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LightningState {
    life: i32,
    flashes: i32,
    pub seed: i64,
}

impl LightningState {
    fn new() -> Self {
        Self {
            life: LIGHTNING_START_LIFE,
            flashes: fastrand::i32(1..=3),
            seed: fastrand::i64(..),
        }
    }
}

impl NonLivingEntity {
    fn new(
        kind: EntityKind,
        uuid: uuid::Uuid,
        position: Position,
        velocity: DVec3,
        y_rot: f32,
        x_rot: f32,
    ) -> Self {
        let item = default_item(kind).map(|kind| ItemStackData::new(kind, 1));
        Self {
            id: 0,
            kind,
            uuid,
            position,
            prev_position: position,
            server_pos: *position,
            velocity,
            y_rot,
            x_rot,
            prev_y_rot: y_rot,
            prev_x_rot: x_rot,
            tick_count: 0,
            owner: None,
            shared_flags: 0,
            no_gravity: false,
            on_ground: false,
            vertical_collision: false,
            vertical_collision_below: false,
            in_water: false,
            horizontal_collision: false,
            first_tick: true,
            item,
            arrow_flags: 0,
            in_ground: false,
            shake_time: 0,
            in_ground_time: 0,
            dealt_damage: false,
            left_owner: false,
            pierce_level: 0,
            pierced: Vec::new(),
            arrow_color: -1,
            trident_loyalty: 0,
            fangs_attacking: false,
            fangs_life_ticks: FANGS_LIFE_TICKS,
            dangerous: false,
            attached_to: None,
            shot_at_angle: false,
            xp_value: 0,
            following_player: None,
            interpolation: None,
            minecart: MinecartState::new(kind),
            block_pos: BlockPos::new(0, 0, 0),
            direction: Direction::South,
            painting: None,
            frame_rotation: 0,
            fuse: if kind == EntityKind::TntMinecart {
                -1
            } else {
                80
            },
            block_state: None,
            start_pos: BlockPos::new(0, 0, 0),
            crystal_time: if kind == EntityKind::EndCrystal {
                fastrand::i32(0..100_000)
            } else {
                0
            },
            beam_target: None,
            shows_bottom: true,
            display: super::display::is_display(kind)
                .then(|| Box::new(super::display::DisplayState::new(kind))),
            interaction_size: (1.0, 1.0),
            interaction_response: false,
            interaction_resized: false,
            color: 0,
            lightning: (kind == EntityKind::LightningBolt).then(LightningState::new),
        }
    }

    /// `AbstractMinecart`'s, `MinecartFurnace`'s synched data; whether
    /// `index` was one of them.
    fn apply_minecart_data(&mut self, index: u8, value: &MetaValue) -> bool {
        match (index, value) {
            (8..=10, value) => return self.minecart.hurt.apply_data(index, value),
            (11, MetaValue::OptionalBlockState(state)) => self.minecart.custom_display = *state,
            (12, MetaValue::Int(offset)) => self.minecart.display_offset = *offset,
            (13, MetaValue::Bool(fuel)) if self.kind == EntityKind::FurnaceMinecart => {
                self.minecart.has_fuel = *fuel;
            }
            _ => return false,
        }
        true
    }

    pub fn is_invisible(&self) -> bool {
        super::shared_flags_invisible(self.shared_flags)
    }

    pub fn is_glowing(&self) -> bool {
        super::shared_flags_glowing(self.shared_flags)
    }

    /// `Entity.isOnFire`: the synced flag, or a fireball's own
    /// `AbstractHurtingProjectile.shouldBurn`, which lights it every tick.
    pub fn is_on_fire(&self) -> bool {
        let burns = matches!(self.kind, EntityKind::Fireball | EntityKind::SmallFireball);
        super::shared_flags_on_fire(self.shared_flags) || burns && self.tick_count > 0
    }

    /// `AbstractArrow.isNoPhysics` on the client: the synced flag.
    pub fn is_no_physics(&self) -> bool {
        self.arrow_flags & FLAG_NO_PHYSICS != 0
    }

    pub fn lerped_position(&self, partial: f32) -> Position {
        self.prev_position.lerp(self.position, partial as f64)
    }

    /// `Entity.getYRot(partial)`: a shortest-way lerp.
    pub fn lerped_y_rot(&self, partial: f32) -> f32 {
        super::lerp_angle(self.prev_y_rot, self.y_rot, partial)
    }

    /// `Entity.getXRot(partial)`: a plain lerp, unlike the yaw's.
    pub fn lerped_x_rot(&self, partial: f32) -> f32 {
        glam::FloatExt::lerp(self.prev_x_rot, self.x_rot, partial)
    }

    /// `EvokerFangs.getAnimationProgress`: 0 until the attack event.
    pub fn bite_progress(&self, partial: f32) -> f32 {
        if !self.fangs_attacking {
            return 0.0;
        }
        let remaining = self.fangs_life_ticks - FANGS_LIFE_OFFSET;
        if remaining <= 0 {
            1.0
        } else {
            1.0 - (remaining as f32 - partial) / FANGS_ATTACK_DURATION
        }
    }

    /// `ExperienceOrb.getIcon`.
    pub fn xp_icon(&self) -> u32 {
        const STEPS: [i32; 10] = [3, 7, 17, 37, 73, 149, 307, 617, 1237, 2477];
        STEPS.iter().filter(|&&step| self.xp_value >= step).count() as u32
    }

    /// `ItemFrame.hasFramedMap`.
    pub fn has_framed_map(&self) -> bool {
        self.item.as_ref().is_some_and(|stack| {
            stack
                .component_patch
                .get(pomme_registry::builtin::DataComponentKind::MapId)
                .is_some()
        })
    }

    /// `HangingEntity.recalculateBoundingBox`: the entity sits at the centre
    /// of the box `calculateBoundingBox` gives for its block and facing.
    fn recalculate_bounding_box(&mut self) {
        if self.is_leash_knot() {
            self.position = Position::from(knot_position(self.block_pos));
            self.prev_position = self.position;
        } else if let Some(aabb) = self.bounding_box() {
            let center = aabb.center();
            self.position = Position::from(center);
            self.prev_position = self.position;
            // `ItemFrame.recalculateBoundingBox` decodes later moves from
            // the centre; a painting keeps the packet's position.
            if is_item_frame(self.kind) {
                self.server_pos = center;
            }
        }
    }

    /// `Painting.calculateBoundingBox` and `ItemFrame.createBoundingBox`.
    pub fn bounding_box(&self) -> Option<Aabb> {
        if self.is_leash_knot() {
            return Some(EntityDimensions::of(self.kind).make_bounding_box(*self.position));
        }
        let direction = self.direction;
        let center = self.block_pos.center() - direction.step() * 0.46875;
        let (center, width, height) = match self.kind {
            EntityKind::Painting => {
                let shape = self.painting.as_ref()?;
                let offset = |size: i32| if size % 2 == 0 { 0.5 } else { 0.0 };
                let center = center
                    + direction.counter_clockwise().step() * offset(shape.width)
                    + DVec3::Y * offset(shape.height);
                (center, shape.width as f64, shape.height as f64)
            }
            _ if is_item_frame(self.kind) => {
                let size = if self.has_framed_map() { 1.0 } else { 0.75 };
                (center, size, size)
            }
            _ => return None,
        };
        let step = direction.step().abs();
        let size = DVec3::new(
            if step.x > 0.0 { 0.0625 } else { width },
            if step.y > 0.0 { 0.0625 } else { height },
            if step.z > 0.0 { 0.0625 } else { width },
        );
        Some(Aabb::new(center - size / 2.0, center + size / 2.0))
    }

    /// `HangingEntity.setDirection` / `ItemFrame.setDirection`; only a frame
    /// sets its pitch.
    fn set_direction(&mut self, direction: Direction) {
        // A painting only hangs on walls (`Validate.isTrue(horizontal)`).
        if self.kind == EntityKind::Painting && !direction.is_horizontal() {
            return;
        }
        self.direction = direction;
        if direction.is_horizontal() {
            if is_item_frame(self.kind) {
                self.x_rot = 0.0;
            }
            self.y_rot = (direction.data_2d() * 90) as f32;
        } else {
            self.x_rot = if direction == Direction::Up {
                -90.0
            } else {
                90.0
            };
            self.y_rot = 0.0;
        }
        self.prev_x_rot = self.x_rot;
        self.prev_y_rot = self.y_rot;
        self.recalculate_bounding_box();
    }

    pub fn is_hanging(&self) -> bool {
        self.kind == EntityKind::Painting || is_item_frame(self.kind)
    }

    pub fn is_leash_knot(&self) -> bool {
        self.kind == EntityKind::LeashKnot
    }

    /// A `BlockAttachedEntity` whose `setPos` re-derives its position from
    /// the block the point is in.
    pub fn is_block_anchored(&self) -> bool {
        self.is_hanging() || self.is_leash_knot()
    }

    /// `Entity.hurtClient` for a projectile's hit: true for a hanging
    /// `BlockAttachedEntity`, a `VehicleEntity` and a `ShulkerBullet`, so the
    /// projectile is spent.
    // TODO: `EndCrystal` and `Cushion` take a player's projectile too.
    pub fn hurt_client(&self) -> bool {
        self.is_block_anchored() || is_minecart(self.kind) || self.kind == EntityKind::ShulkerBullet
    }

    /// `AbstractArrow.setInGround`: the client's own `set`, which fires
    /// `onSyncedDataUpdated` only for a change.
    fn set_in_ground(&mut self, in_ground: bool) {
        if in_ground != self.in_ground {
            self.sync_in_ground(in_ground);
        }
    }

    /// `IN_GROUND` from the server, which fires `onSyncedDataUpdated` changed
    /// or not: a landing quivers.
    fn sync_in_ground(&mut self, in_ground: bool) {
        self.in_ground = in_ground;
        if in_ground && !self.first_tick && self.shake_time <= 0 {
            self.shake_time = SHAKE_TIME;
        }
    }

    /// `Entity.isPickable`: `BlockAttachedEntity`, `EndCrystal`,
    /// `Interaction`, `PrimedTnt`, `FallingBlockEntity`, `ShulkerBullet`, and
    /// `Projectile` for a `#redirectable_projectile`.
    pub fn is_pickable(&self) -> bool {
        self.is_block_anchored()
            || self.picks_by_its_box()
            || self.kind == EntityKind::ShulkerBullet
            || tags::entities::REDIRECTABLE_PROJECTILE.contains(&self.kind)
    }

    /// `Entity.canBeHitByProjectile`: alive and pickable, but never an
    /// interaction.
    pub fn can_be_hit_by_projectile(&self) -> bool {
        self.kind != EntityKind::Interaction && self.is_pickable()
    }

    /// The pickable kinds whose box is just their dimensions: the end
    /// crystal, the interaction, lit TNT, the falling block and the cushion
    /// (a `BlockAttachedEntity` that keeps `makeBoundingBox`), and the
    /// minecarts (`isPickable`).
    fn picks_by_its_box(&self) -> bool {
        is_minecart(self.kind)
            || matches!(
                self.kind,
                EntityKind::EndCrystal
                    | EntityKind::Interaction
                    | EntityKind::Cushion
                    | EntityKind::Tnt
                    | EntityKind::FallingBlock
            )
    }

    /// The box a pick ray tests: the bounding box grown by `getPickRadius`,
    /// 1 for a pickable projectile.
    pub fn pick_box(&self) -> Option<Aabb> {
        if self.is_block_anchored() {
            self.bounding_box()
        } else if self.picks_by_its_box() {
            Some(self.dimensions_box(*self.position))
        } else {
            Some(self.dimensions_box(*self.position).inflate(DVec3::ONE))
        }
    }

    /// Its width and height; an interaction's are its data
    /// (`Interaction.getDimensions`).
    fn size(&self) -> (f32, f32) {
        if self.kind == EntityKind::Interaction {
            self.interaction_size
        } else {
            let size = EntityDimensions::of(self.kind);
            (size.width, size.height)
        }
    }

    /// Its box at `position`.
    pub fn dimensions_box(&self, position: DVec3) -> Aabb {
        let (width, height) = self.size();
        let aabb = Aabb::from_center(position, f64::from(width) / 2.0, f64::from(height) / 2.0);
        if is_wind_charge(self.kind) {
            aabb.offset(DVec3::new(0.0, WIND_CHARGE_BOX_DROP, 0.0))
        } else {
            aabb
        }
    }

    /// Where its `seat`th passenger rides (`getPassengerRidingPosition`),
    /// from its `dimensions`.
    pub fn passenger_attachment(&self, seat: usize, rider: EntityKind) -> DVec3 {
        // `AbstractMinecart.getPassengerAttachmentPoint`.
        if is_minecart(self.kind)
            && matches!(rider, EntityKind::Villager | EntityKind::WanderingTrader)
        {
            return DVec3::ZERO;
        }
        let height = if self.interaction_resized {
            self.interaction_size.1
        } else {
            EntityDimensions::of(self.kind).height
        };
        EntityDimensions::passenger_attachment(self.kind, height, seat, self.y_rot)
    }

    /// `Entity.setPos` after a server move; a hanging entity's `setPos`
    /// (`BlockAttachedEntity`) re-derives it from the block the point is in.
    /// `may_snap` for a position sync or teleport, which snap a jump over 64
    /// blocks where a move packet always eases.
    fn set_position(&mut self, position: Position, may_snap: bool) {
        if self.is_block_anchored() {
            self.block_pos = BlockPos::containing(*position);
            self.recalculate_bounding_box();
        } else if self.snaps_moves()
            || may_snap && self.position.distance_squared(*position) > 4096.0
        {
            // `snapTo`.
            self.interpolation = None;
            self.prev_position = position;
            self.position = position;
        } else if self.interpolation_steps().is_some() {
            self.interpolate_to(Some(*position), None);
        } else {
            self.position = position;
        }
    }

    /// `AbstractInterpolationHandler.interpolateTo` with steps to ease over:
    /// what the move leaves out stays the target under way, else the
    /// entity's own, and an interpolation already heading there is kept.
    fn interpolate_to(&mut self, position: Option<DVec3>, rotation: Option<(f32, f32)>) {
        let Some(steps) = self.interpolation_steps() else {
            return;
        };
        let current = self.interpolation.unwrap_or(Interpolation {
            position: *self.position,
            y_rot: self.y_rot,
            x_rot: self.x_rot,
            steps,
        });
        let (y_rot, x_rot) = rotation.unwrap_or((current.y_rot, current.x_rot));
        let target = Interpolation {
            position: position.unwrap_or(current.position),
            y_rot,
            x_rot,
            steps,
        };
        if self
            .interpolation
            .is_none_or(|active| !active.heads_to(&target))
        {
            self.interpolation = Some(target);
        }
    }

    /// The steps a move eases over: an orb's or a minecart's
    /// `LinearInterpolationHandler`, a display's `posRotInterpolationDuration`,
    /// none for the rest.
    fn interpolation_steps(&self) -> Option<u32> {
        if self.minecart.lerp.is_some() {
            return Some(0);
        }
        if self.kind == EntityKind::ExperienceOrb || is_minecart(self.kind) {
            return Some(INTERPOLATION_STEPS);
        }
        Some(self.display.as_ref()?.pos_rot_duration.max(0) as u32)
    }

    /// `AbstractInterpolationHandler.interpolateTo` with no steps, which
    /// snaps a move, its rotation and the last tick's to it.
    fn snaps_moves(&self) -> bool {
        self.interpolation_steps() == Some(0)
    }
}

/// `LinearInterpolationHandler.InterpolationData`: where a move eases to and
/// the ticks left.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Interpolation {
    position: DVec3,
    y_rot: f32,
    x_rot: f32,
    steps: u32,
}

impl Interpolation {
    /// `PositionAndRotation.is`.
    fn heads_to(&self, other: &Self) -> bool {
        (self.position, self.y_rot, self.x_rot) == (other.position, other.y_rot, other.x_rot)
    }
}

/// An entity being picked up (`ItemPickupParticle`): its state frozen at the
/// pickup, drawn flying to the collector over three ticks.
pub struct NonLivingPickup {
    pub entity: NonLivingEntity,
    start: Position,
    collector: i32,
    /// Where the collector was last tick and is now (`targetXOld`, `targetX`).
    prev_target: Position,
    target: Position,
    life: u32,
}

impl NonLivingPickup {
    /// `ItemPickupParticleGroup.fromParticle`: toward the collector's lerped
    /// position, on squared time.
    pub fn position(&self, partial: f32) -> Position {
        let t = (self.life as f32 + partial) / PICKUP_LIFE as f32;
        let target = self.prev_target.lerp(self.target, partial as f64);
        self.start.lerp(target, (t * t) as f64)
    }
}

/// A player an orb can follow.
pub struct OrbTarget {
    pub id: i32,
    pub position: DVec3,
    pub eye_height: f64,
    /// `isDeadOrDying`.
    pub dead: bool,
}

/// The client's view of the world the tick reads: chunks for collision and
/// the players an orb follows.
pub struct TickWorld<'a> {
    pub chunks: &'a ChunkStore,
    pub block_state_table: BlockStateTable,
    pub tags: &'a BlockTags,
    /// Every non-spectator player, the local one included, for
    /// `ExperienceOrb.followNearbyPlayer`.
    pub players: &'a [OrbTarget],
    /// A returning trident's owner, by id, if the client has it.
    pub owner_of: &'a dyn Fn(i32) -> Option<TridentOwner>,
    /// Where a pickup flies to on a collector, by id (`ItemPickupParticle`).
    pub pickup_target_of: &'a dyn Fn(i32) -> Option<Position>,
    /// What a projectile can hit (`canBeHitByProjectile`: alive and
    /// pickable), as the tick began.
    pub targets: &'a [HitTarget],
    /// `Entity.doTeamsAllowDamage` between two players, by id.
    pub teams_allow_damage: &'a dyn Fn(i32, i32) -> bool,
    /// `Level.getGameTime`.
    pub game_time: u64,
}

/// An entity a projectile can hit.
#[derive(Clone, Copy, Debug)]
pub struct HitTarget {
    pub id: i32,
    pub position: DVec3,
    pub aabb: Aabb,
    /// `getRootVehicle`'s id.
    pub root: i32,
    pub is_player: bool,
    /// Its `hurtClient` takes an arrow's hit: a hanging entity's or a
    /// vehicle's, so a non-piercing arrow goes.
    pub takes_arrow: bool,
    /// `Entity.deflection` isn't `NONE` for an arrow: a breeze's.
    pub deflects_arrows: bool,
    /// `AbstractWindCharge.canHitEntity` refuses it: another wind charge or
    /// an end crystal.
    pub wind_charges_pass: bool,
}

/// What `ThrownTrident.tick` reads off its owner.
#[derive(Clone, Copy)]
pub struct TridentOwner {
    pub eye: DVec3,
    pub is_player: bool,
    /// `isAlive`.
    pub alive: bool,
    pub width: f64,
}

#[derive(Default)]
pub struct NonLivingStore {
    entities: HashMap<i32, NonLivingEntity>,
    pickups: Vec<NonLivingPickup>,
    /// The particles entities asked for this tick, until
    /// [`Self::take_particles`] drains them.
    particles: Vec<EntityParticle>,
    /// The bolts whose strike sounds are due and where, until
    /// [`Self::take_strikes`] drains them.
    strikes: Vec<(i32, Position)>,
    /// A bolt flashed the sky this tick, until [`Self::take_sky_flash`].
    sky_flash: bool,
    /// `AbstractMinecart.useExperimentalMovement`, from the enabled features.
    experimental_minecarts: bool,
}

/// A particle an entity's tick adds to the level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityParticle {
    pub kind: ServerParticleKind,
    pub pos: DVec3,
    pub velocity: DVec3,
}

impl EntityParticle {
    /// A particle at rest `lift` above `pos`.
    fn above(kind: ServerParticleKind, pos: DVec3, lift: f64) -> Self {
        Self {
            kind,
            pos: pos + DVec3::Y * lift,
            velocity: DVec3::ZERO,
        }
    }
}

impl NonLivingStore {
    pub fn set_experimental_minecarts(&mut self, enabled: bool) {
        self.experimental_minecarts = enabled;
    }

    pub fn experimental_minecarts(&self) -> bool {
        self.experimental_minecarts
    }

    /// The minecarts' boxes.
    pub fn minecart_boxes(&self) -> impl Iterator<Item = Aabb> + '_ {
        self.entities
            .values()
            .filter(|e| is_minecart(e.kind))
            .map(|e| e.dimensions_box(*e.position))
    }

    /// `handleMinecartAlongTrack`.
    pub fn add_minecart_steps(&mut self, id: i32, steps: &[MinecartStep]) {
        if let Some(lerp) = self
            .entities
            .get_mut(&id)
            .and_then(|e| e.minecart.lerp.as_mut())
        {
            lerp.push(steps);
        }
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn entities(&self) -> impl Iterator<Item = (i32, &NonLivingEntity)> {
        self.entities.iter().map(|(&id, e)| (id, e))
    }

    /// The rockets attached to entity `id`, each boosting it once a tick.
    pub fn rockets_attached_to(&self, id: i32) -> usize {
        self.entities
            .values()
            .filter(|e| e.attached_to == Some(id))
            .count()
    }

    /// The particles entities asked for since the last call.
    pub fn take_particles(&mut self) -> Vec<EntityParticle> {
        std::mem::take(&mut self.particles)
    }

    /// The bolts that struck since the last call.
    pub fn take_strikes(&mut self) -> Vec<(i32, Position)> {
        std::mem::take(&mut self.strikes)
    }

    /// Whether a bolt's `setSkyFlashTime(2)` ran since the last call.
    pub fn take_sky_flash(&mut self) -> bool {
        std::mem::take(&mut self.sky_flash)
    }

    /// `AbstractMinecart.animateHurt`, from a hurt animation packet.
    pub fn animate_hurt(&mut self, id: i32) {
        if let Some(e) = self.entities.get_mut(&id)
            && is_minecart(e.kind)
        {
            e.minecart.hurt.animate();
        }
    }

    /// `MinecartTNT.handleEntityEvent`: the event that primes the fuse.
    pub fn handle_event(&mut self, id: i32, event: i8) {
        if let Some(e) = self.entities.get_mut(&id)
            && e.kind == EntityKind::TntMinecart
            && event == PRIME_FUSE_EVENT
        {
            e.fuse = PRIMED_FUSE;
        }
    }

    pub fn get(&self, id: i32) -> Option<&NonLivingEntity> {
        self.entities.get(&id)
    }

    /// `MinecartFurnace.addFuel` for a click the player made.
    pub fn add_fuel(&mut self, id: i32) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.minecart.add_fuel();
        }
    }

    pub fn pickups(&self) -> &[NonLivingPickup] {
        &self.pickups
    }

    /// `ClientPacketListener.handleAddEntity` for a kind this store tracks:
    /// `recreateFromPacket`, with each class's use of `data`.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        &mut self,
        id: i32,
        kind: EntityKind,
        uuid: uuid::Uuid,
        position: Position,
        velocity: DVec3,
        y_rot: f32,
        x_rot: f32,
        data: i32,
    ) {
        let mut entity = NonLivingEntity::new(kind, uuid, position, velocity, y_rot, x_rot);
        entity.id = id;
        if self.experimental_minecarts && is_minecart(kind) {
            entity.minecart.lerp = Some(MinecartLerp::default());
        }
        if entity.is_hanging() {
            entity.block_pos = BlockPos::containing(*position);
            entity.set_direction(Direction::from_3d(data));
        } else if entity.is_leash_knot() {
            entity.set_position(position, false);
        } else if kind == EntityKind::FallingBlock {
            // `FallingBlockEntity.recreateFromPacket`.
            entity.block_state = Some(data as u32);
            entity.start_pos = BlockPos::containing(*position);
        } else if kind == EntityKind::ExperienceOrb {
            // Native servers send 0 here and the value as data; the
            // translation carries an older wire's `add_experience_orb`
            // value here instead.
            entity.xp_value = data;
        }
        self.entities.insert(id, entity);
    }

    /// `Projectile.recreateFromPacket`: the add-entity data names the owner,
    /// which the caller passes only if that entity is loaded.
    pub fn set_owner(&mut self, id: i32, owner: i32) {
        if let Some(e) = self.entities.get_mut(&id)
            && !e.is_block_anchored()
            && e.kind != EntityKind::ExperienceOrb
        {
            e.owner = Some(owner);
        }
    }

    pub fn contains(&self, id: i32) -> bool {
        self.entities.contains_key(&id)
    }

    /// A move packet, decoded against the server's last position
    /// (`VecDeltaCodec.decode`), not where the client has simulated it to.
    pub fn move_delta(&mut self, id: i32, delta: DVec3, on_ground: bool) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.server_pos += delta;
            e.set_position(Position::from(e.server_pos), false);
            e.on_ground = on_ground;
        }
    }

    /// `handleEntityPositionSync` (no velocity) or `handleTeleportEntity`;
    /// [`Self::rotate`] follows with the rest.
    pub fn teleport(&mut self, id: i32, position: Position, velocity: Option<DVec3>) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.server_pos = *position;
            e.set_position(position, true);
            if let Some(velocity) = velocity {
                e.velocity = velocity;
            }
        }
    }

    /// A move packet's rotation, which these entities snap to
    /// (`InterpolationHandler.NO_OP`), and its `setOnGround`.
    pub fn rotate(&mut self, id: i32, y_rot: f32, x_rot: f32, on_ground: bool) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.on_ground = on_ground;
            if e.snaps_moves() {
                e.y_rot = y_rot;
                e.x_rot = x_rot;
                e.prev_y_rot = y_rot;
                e.prev_x_rot = x_rot;
            } else if e.interpolation_steps().is_some() {
                e.interpolate_to(None, Some((y_rot, x_rot)));
            } else if !e.is_hanging() {
                e.y_rot = y_rot;
                e.x_rot = x_rot;
            }
        }
    }

    /// `EvokerFangs.handleEntityEvent`'s event 4: the bite starts. Returns
    /// where it was, for the sound.
    pub fn start_fangs_attack(&mut self, id: i32) -> Option<Position> {
        let e = self
            .entities
            .get_mut(&id)
            .filter(|e| e.kind == EntityKind::EvokerFangs)?;
        e.fangs_attacking = true;
        Some(e.position)
    }

    /// `DATA_POSE`, whose `refreshDimensions` takes an interaction's size
    /// into its `dimensions`.
    pub fn set_pose(&mut self, id: i32) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.interaction_resized |= e.kind == EntityKind::Interaction;
        }
    }

    /// The start of `rideTick`: a passenger's motion dropped before it
    /// ticks.
    pub fn drop_motion(&mut self, id: i32) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.velocity = DVec3::ZERO;
        }
    }

    /// `positionRider`: a passenger seated at `feet` after it ticks.
    pub fn seat(&mut self, id: i32, feet: DVec3) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.position = Position::from(feet);
        }
    }

    /// `Entity.lerpMotion`; an arrow also leaves the ground once it moves
    /// (`AbstractArrow.lerpMotion`).
    pub fn set_motion(&mut self, id: i32, velocity: DVec3) {
        if let Some(e) = self.entities.get_mut(&id) {
            e.velocity = velocity;
            if is_arrow(e.kind) && velocity.length_squared() > 0.0 {
                e.in_ground = false;
            }
        }
    }

    pub fn remove(&mut self, ids: &[i32]) {
        for id in ids {
            self.entities.remove(id);
        }
    }

    pub fn clear(&mut self) {
        self.entities.clear();
        self.pickups.clear();
    }

    /// `onSyncedDataUpdated` for the scalar values these classes sync.
    pub fn apply_entity_data(&mut self, id: i32, index: u8, value: MetaValue) {
        let Some(e) = self.entities.get_mut(&id) else {
            return;
        };
        match (index, value) {
            (0, MetaValue::Byte(flags)) => e.shared_flags = flags,
            (5, MetaValue::Bool(no_gravity)) => e.no_gravity = no_gravity,
            // `HangingEntity.DATA_DIRECTION`.
            (8, MetaValue::Direction(direction)) if e.is_hanging() => {
                e.set_direction(Direction::from_3d(direction as i32));
            }
            // `ExperienceOrb.DATA_VALUE`.
            (8, MetaValue::Int(value)) if e.kind == EntityKind::ExperienceOrb => {
                e.xp_value = value;
            }
            // `AbstractArrow.ID_FLAGS` and `IN_GROUND`.
            (8, MetaValue::Byte(flags)) if is_arrow(e.kind) => e.arrow_flags = flags,
            (9, MetaValue::Byte(level)) if is_arrow(e.kind) => e.pierce_level = level,
            (10, MetaValue::Bool(in_ground)) if is_arrow(e.kind) => e.sync_in_ground(in_ground),
            // `Arrow.ID_EFFECT_COLOR`.
            (11, MetaValue::Int(color)) if e.kind == EntityKind::Arrow => e.arrow_color = color,
            // `ThrownTrident.ID_LOYALTY`.
            (11, MetaValue::Byte(loyalty)) if e.kind == EntityKind::Trident => {
                e.trident_loyalty = loyalty;
            }
            (8, MetaValue::Bool(dangerous)) if e.kind == EntityKind::WitherSkull => {
                e.dangerous = dangerous;
            }
            // `FireworkRocketEntity.DATA_ATTACHED_TO_TARGET` and
            // `DATA_SHOT_AT_ANGLE`.
            (9, MetaValue::OptionalUnsignedInt(attached))
                if e.kind == EntityKind::FireworkRocket =>
            {
                e.attached_to = attached.map(|id| id as i32);
            }
            (10, MetaValue::Bool(angled)) if e.kind == EntityKind::FireworkRocket => {
                e.shot_at_angle = angled;
            }
            // `ItemFrame.DATA_ROTATION`.
            (10, MetaValue::Int(rotation)) if is_item_frame(e.kind) => e.frame_rotation = rotation,
            (8, MetaValue::Int(fuse)) if e.kind == EntityKind::Tnt => e.fuse = fuse,
            (index, value) if is_minecart(e.kind) && e.apply_minecart_data(index, &value) => {}
            (9, MetaValue::BlockState(state)) if e.kind == EntityKind::Tnt => {
                e.block_state = Some(state);
            }
            (8, MetaValue::OptionalBlockPos(target)) if e.kind == EntityKind::EndCrystal => {
                e.beam_target = target;
            }
            (9, MetaValue::Bool(shows)) if e.kind == EntityKind::EndCrystal => {
                e.shows_bottom = shows;
            }
            (8, MetaValue::Int(color)) if e.kind == EntityKind::Cushion => {
                e.color = color.clamp(0, 15) as u8;
            }
            (8, MetaValue::Float(width)) if e.kind == EntityKind::Interaction => {
                e.interaction_size.0 = width;
                e.interaction_resized = true;
            }
            (9, MetaValue::Float(height)) if e.kind == EntityKind::Interaction => {
                e.interaction_size.1 = height;
                e.interaction_resized = true;
            }
            (10, MetaValue::Bool(response)) if e.kind == EntityKind::Interaction => {
                e.interaction_response = response;
            }
            (23, MetaValue::BlockState(state)) if e.kind == EntityKind::BlockDisplay => {
                e.block_state = Some(state);
                if let Some(display) = &mut e.display {
                    display.content_changed();
                }
            }
            (index, value) => {
                if let Some(display) = &mut e.display {
                    display.apply(index, value);
                }
            }
        }
    }

    /// The item stack value at `index`: `DATA_ITEM_STACK` (8) on the thrown
    /// items, fireworks and ominous item spawners, `ItemFrame.DATA_ITEM` (9),
    /// and `ItemDisplay.DATA_ITEM_STACK_ID` (23).
    pub fn set_item(&mut self, id: i32, index: u8, item: Option<ItemStackData>) {
        let Some(e) = self.entities.get_mut(&id) else {
            return;
        };
        let slot = match e.kind {
            kind if is_item_frame(kind) => 9,
            EntityKind::ItemDisplay => 23,
            _ => 8,
        };
        let holds_item = is_item_frame(e.kind)
            || matches!(
                e.kind,
                EntityKind::ItemDisplay | EntityKind::OminousItemSpawner
            )
            || default_item(e.kind).is_some();
        if index != slot || !holds_item {
            return;
        }
        e.item = item;
        if let Some(display) = &mut e.display {
            display.content_changed();
        }
        if is_item_frame(e.kind) {
            // `ItemFrame.onItemChanged`: a map widens the box.
            e.recalculate_bounding_box();
        }
    }

    /// `TextDisplay.DATA_TEXT_ID`, styled.
    pub fn set_display_text(&mut self, id: i32, text: Vec<crate::ui::text::TextSpan>) {
        if let Some(e) = self.entities.get_mut(&id)
            && e.kind == EntityKind::TextDisplay
            && let Some(display) = &mut e.display
        {
            display.set_text(text);
        }
    }

    pub fn set_painting(&mut self, id: i32, shape: Option<PaintingShape>) {
        if let Some(e) = self.entities.get_mut(&id)
            && e.kind == EntityKind::Painting
        {
            e.painting = shape;
            e.recalculate_bounding_box();
        }
    }

    /// `ClientPacketListener.handleTakeItemEntity` for an orb or arrow: a
    /// pickup particle flies a frozen copy to the collector, when the client
    /// has one. Returns where it was, for the sound; the caller removes an
    /// arrow, while an orb waits for the server's removal, since one orb can
    /// be picked up several times.
    pub fn pickup(&mut self, id: i32, collector: Option<(i32, Position)>) -> Option<Position> {
        let entity = self.entities.get(&id)?;
        let start = entity.position;
        if let Some((collector, target)) = collector {
            self.pickups.push(NonLivingPickup {
                entity: entity.clone(),
                start,
                collector,
                prev_target: target,
                target,
                life: 0,
            });
        }
        Some(start)
    }

    /// The client tick; returns the ids it discarded (a returned trident,
    /// spent TNT, a falling block of air).
    pub fn tick(&mut self, world: &TickWorld<'_>) -> Vec<i32> {
        let mut discarded = Vec::new();
        let particles = &mut self.particles;
        let (strikes, sky_flash) = (&mut self.strikes, &mut self.sky_flash);
        self.entities.retain(|&id, e| {
            // Entities outside loaded chunks don't tick.
            if !super::chunk_loaded(world.chunks, *e.position) {
                return true;
            }
            // `Entity.commonTick`.
            e.prev_position = e.position;
            e.prev_y_rot = e.y_rot;
            e.prev_x_rot = e.x_rot;
            if let Some(target) = e.interpolation.as_mut() {
                // `LinearInterpolationHandler.doInterpolate`.
                let alpha = 1.0 / target.steps as f64;
                e.position = e.position.lerp(Position::from(target.position), alpha);
                e.y_rot = super::lerp_angle(e.y_rot, target.y_rot, alpha as f32);
                e.x_rot = glam::FloatExt::lerp(e.x_rot, target.x_rot, alpha as f32);
                target.steps -= 1;
                if target.steps == 0 {
                    e.interpolation = None;
                }
            }
            e.tick_count += 1;
            let alive = match e.kind {
                kind if is_arrow(kind) => tick_arrow(e, id, world),
                EntityKind::Tnt => tick_tnt(e, world, particles),
                kind if is_minecart(kind) => {
                    tick_minecart(e, world, particles);
                    true
                }
                EntityKind::FallingBlock => tick_falling_block(e, world),
                kind if thrown_item_style(kind).is_some() || is_hurting_projectile(kind) => {
                    tick_thrown(e, id, world, particles);
                    true
                }
                EntityKind::FireworkRocket => {
                    tick_firework(e, world);
                    true
                }
                EntityKind::LlamaSpit => tick_llama_spit(e, world),
                EntityKind::EvokerFangs => {
                    tick_evoker_fangs(e, particles);
                    true
                }
                EntityKind::ExperienceOrb => {
                    tick_orb(e, world);
                    true
                }
                EntityKind::EndCrystal => {
                    e.crystal_time += 1;
                    true
                }
                EntityKind::LightningBolt => tick_lightning(id, e, strikes, sky_flash),
                EntityKind::ShulkerBullet => {
                    tick_shulker_bullet(e, particles);
                    true
                }
                EntityKind::OminousItemSpawner => {
                    if world.game_time.is_multiple_of(5) {
                        add_ominous_spawning(*e.position, particles);
                    }
                    true
                }
                _ if let Some(display) = &mut e.display => {
                    display.tick(e.tick_count);
                    true
                }
                _ => true,
            };
            // An arrow clears it in `tick_arrow`, which a stuck one skips.
            if !is_arrow(e.kind) {
                e.first_tick = false;
            }
            if !alive {
                discarded.push(id);
            }
            alive
        });
        // `ItemPickupParticle.tick`.
        self.pickups.retain_mut(|p| {
            p.life += 1;
            p.prev_target = p.target;
            if let Some(target) = (world.pickup_target_of)(p.collector) {
                p.target = target;
            }
            p.life < PICKUP_LIFE
        });
        discarded
    }
}

impl TickWorld<'_> {
    fn collision(&self) -> CollisionWorld<'_> {
        CollisionWorld::new(self.chunks, self.block_state_table)
    }
}

/// `Level.clip` with `ClipContext.Block.COLLIDER`: where the segment first
/// enters a block's collision shape, or the start if it's already inside.
fn clip_blocks(
    world: &TickWorld<'_>,
    from: DVec3,
    to: DVec3,
    ctx: &CollisionContext,
) -> Option<DVec3> {
    let collision = world.collision();
    crate::physics::collision::traverse_blocks(from, to, |pos| {
        // World-space boxes, as local ones at no offset.
        let boxes: Vec<_> = collision
            .block_boxes(pos, ctx)
            .iter()
            .map(|b| [b.min.x, b.min.y, b.min.z, b.max.x, b.max.y, b.max.z])
            .collect();
        crate::player::interaction::clip_shape(from, to, DVec3::ZERO, &boxes).map(|(hit, _)| hit)
    })
}

/// Whether `pos` lies inside a collision box of the block it's in
/// (`AbstractArrow.tick`'s opening check).
fn inside_collision(world: &TickWorld<'_>, pos: DVec3) -> bool {
    world
        .collision()
        .block_boxes(BlockPos::containing(pos), &CollisionContext::EMPTY)
        .iter()
        .any(|aabb| aabb.contains(pos))
}

/// `Projectile.lerpRotation`: a fifth of the way along the short arc.
fn lerp_rotation(from: f32, to: f32) -> f32 {
    let from = wrap_towards(from, to);
    from + (to - from) * 0.2
}

/// `from` moved by whole turns to within half a turn of `to`.
fn wrap_towards(mut from: f32, to: f32) -> f32 {
    while to - from < -180.0 {
        from -= 360.0;
    }
    while to - from >= 180.0 {
        from += 360.0;
    }
    from
}

/// `atan2` in degrees, with vanilla's radians-to-degrees constant.
fn atan2_degrees(y: f64, x: f64) -> f32 {
    (y.atan2(x) * 57.295_776_367_187_5) as f32
}

/// The pitch and yaw `movement` points along (`Projectile.updateRotation`'s
/// targets).
fn movement_angles(movement: DVec3) -> (f32, f32) {
    (
        atan2_degrees(movement.y, movement.x.hypot(movement.z)),
        atan2_degrees(movement.x, movement.z),
    )
}

/// `ThrownTrident.tick`'s return ahead of the arrow tick: after a few ticks
/// in the ground a loyal trident flies back to its owner, and is discarded
/// once its owner is gone or, for a mob, reached. Whether it lives on.
fn tick_trident_return(e: &mut NonLivingEntity, world: &TickWorld<'_>) -> bool {
    if e.in_ground_time > 4 {
        e.dealt_damage = true;
    }
    if e.trident_loyalty == 0 || !(e.dealt_damage || e.is_no_physics()) {
        return true;
    }
    let Some(owner) = e.owner.and_then(world.owner_of) else {
        return true;
    };
    // `isAcceptibleReturnOwner`: a client never sees a `ServerPlayer`.
    if !owner.alive {
        return false;
    }
    let to_owner = owner.eye - *e.position;
    if !owner.is_player && to_owner.length() < owner.width + 1.0 {
        return false;
    }
    e.arrow_flags |= FLAG_NO_PHYSICS;
    let loyalty = f64::from(e.trident_loyalty);
    e.position.y += to_owner.y * 0.015 * loyalty;
    e.velocity = e.velocity * 0.95 + crate::util::java_normalize(to_owner) * (0.05 * loyalty);
    true
}

/// `AbstractArrow.tick` as the client runs it; hits, despawning and falling
/// are server-side. Whether it lives on.
// TODO: a crit arrow's CRIT trail and the underwater bubbles.
fn tick_arrow(e: &mut NonLivingEntity, id: i32, world: &TickWorld<'_>) -> bool {
    if e.kind == EntityKind::Trident && !tick_trident_return(e, world) {
        return false;
    }
    let physics = !e.is_no_physics();
    let movement = e.velocity;
    if physics && inside_collision(world, *e.position) {
        e.velocity = DVec3::ZERO;
        e.set_in_ground(true);
    }
    if e.shake_time > 0 {
        e.shake_time -= 1;
    }
    if e.in_ground && physics {
        e.in_ground_time += 1;
        return true;
    }
    e.in_ground_time = 0;
    // `getWaterInertia`.
    let water_inertia = f64::from(if e.kind == EntityKind::Trident {
        0.99f32
    } else {
        0.6
    });
    if e.in_water {
        e.velocity *= water_inertia;
    }
    let (x_rot, mut y_rot) = movement_angles(movement);
    if !physics {
        y_rot = movement_angles(-movement).1;
    }
    e.x_rot = lerp_rotation(e.x_rot, x_rot);
    e.y_rot = lerp_rotation(e.y_rot, y_rot);
    check_left_owner(e, id, world);
    if physics {
        if !step_move_and_hit(e, id, world, movement) {
            return false;
        }
    } else {
        e.position += movement;
    }
    if !e.in_water {
        e.velocity *= f64::from(0.99f32);
    }
    if physics && !e.in_ground && !e.no_gravity {
        e.velocity.y -= 0.05;
    }
    // `super.tick()`: `baseTick`, with `AbstractArrow.isPushedByFluid`.
    update_in_water(e, world, !e.in_ground);
    e.first_tick = false;
    true
}

/// Where `movement` first enters a block's collision shape, as the
/// projectile asks (`ClipContext` with its entity).
fn block_hit(e: &NonLivingEntity, world: &TickWorld<'_>, movement: DVec3) -> Option<DVec3> {
    clip_blocks(
        world,
        *e.position,
        *e.position + movement,
        &projectile_context(e),
    )
}

/// `AbstractArrow.stepMoveAndHit` as the client runs it: to the first
/// entity on the way, or to the block it hits. Whether it lives on.
fn step_move_and_hit(
    e: &mut NonLivingEntity,
    id: i32,
    world: &TickWorld<'_>,
    movement: DVec3,
) -> bool {
    let block = block_hit(e, world, movement);
    let to = block.unwrap_or(*e.position + movement);
    loop {
        let from = *e.position;
        let mut hits = arrow_hits(e, id, world, from, to);
        hits.sort_by(|a, b| {
            let distance = |hit: &(HitTarget, DVec3)| from.distance_squared(hit.0.position);
            distance(a).total_cmp(&distance(b))
        });
        let Some(&(_, location)) = hits.first() else {
            e.position = Position::from(to);
            if block.is_some() {
                // `onHitBlock`: back off the face, stop and quiver.
                e.position -= crate::util::java_signum(movement) * f64::from(0.05f32);
                e.velocity = DVec3::ZERO;
                e.set_in_ground(true);
                e.shake_time = SHAKE_TIME;
                e.arrow_flags &= !FLAG_CRIT;
                e.pierce_level = 0;
                e.pierced.clear();
            }
            return true;
        };
        e.position = Position::from(location);
        // `hitTargetsOrDeflectSelf`: a deflection ends the step, with no hit
        // (the server turns the arrow).
        for (target, _) in &hits {
            if target.deflects_arrows {
                return true;
            }
            if !arrow_hit_entity(e, target) {
                return false;
            }
        }
        if e.pierce_level == 0 {
            return true;
        }
    }
}

/// `onHitEntity` as the client runs it: damage and knockback are the
/// server's. Whether the arrow lives on.
fn arrow_hit_entity(e: &mut NonLivingEntity, target: &HitTarget) -> bool {
    if e.kind == EntityKind::Trident {
        // `ThrownTrident.onHitEntity`.
        e.dealt_damage = true;
        return true;
    }
    if e.pierce_level > 0 {
        if e.pierced.len() > usize::from(e.pierce_level) {
            return false;
        }
        e.pierced.push(target.id);
    }
    !(target.takes_arrow && e.pierce_level == 0)
}

/// `findHitEntities`: every entity the segment passes within the margin of;
/// a trident's (`ThrownTrident.findHitEntities`) is the nearest alone, and
/// none once it has dealt damage.
fn arrow_hits(
    e: &NonLivingEntity,
    id: i32,
    world: &TickWorld<'_>,
    from: DVec3,
    to: DVec3,
) -> Vec<(HitTarget, DVec3)> {
    if e.kind == EntityKind::Trident {
        return if e.dealt_damage {
            Vec::new()
        } else {
            nearest_entity_hit(e, id, world, from, to)
                .into_iter()
                .collect()
        };
    }
    // `ProjectileUtil.getManyEntityHitResult`, without the hits from inside.
    let margin = hit_margin(e);
    hit_candidates(e, id, world)
        .filter_map(|target| {
            if let Some(hit) = target.aabb.clip(from, to) {
                return Some((target, hit));
            }
            if margin <= 0.0 {
                return None;
            }
            let outside = target.aabb.inflate(DVec3::splat(margin)).clip(from, to)?;
            // Only if no block stands between the grown box and the real one.
            let center = target.aabb.center();
            let towards =
                clip_blocks(world, outside, center, &projectile_context(e)).unwrap_or(center);
            target
                .aabb
                .clip(outside, towards)
                .map(|_| (target, outside))
        })
        .collect()
}

/// `ProjectileUtil.getEntityHitResult` with the projectile's margin: the
/// nearest entity the segment passes within it of.
fn nearest_entity_hit(
    e: &NonLivingEntity,
    id: i32,
    world: &TickWorld<'_>,
    from: DVec3,
    to: DVec3,
) -> Option<(HitTarget, DVec3)> {
    let margin = DVec3::splat(hit_margin(e));
    hit_candidates(e, id, world)
        .filter_map(|target| Some((target, target.aabb.inflate(margin).clip(from, to)?)))
        .min_by(|a, b| {
            from.distance_squared(a.1)
                .total_cmp(&from.distance_squared(b.1))
        })
}

/// `ProjectileUtil.computeMargin`: a young projectile's targets don't grow.
fn hit_margin(e: &NonLivingEntity) -> f64 {
    f64::from(((e.tick_count as f32 - 2.0) / 20.0).clamp(0.0, 0.3))
}

/// The targets in the projectile's search box (its box swept by its
/// velocity, grown by 1) that `Projectile.canHitEntity` lets through: not
/// itself, nor its owner's vehicle and riders until it has left them; for an
/// arrow, not what it has pierced, nor a player its owning player's team
/// spares (`AbstractArrow.canHitEntity`).
fn hit_candidates<'w>(
    e: &'w NonLivingEntity,
    id: i32,
    world: &'w TickWorld<'_>,
) -> impl Iterator<Item = HitTarget> + 'w {
    let search = search_box(e);
    let owner_root = owner_root(e, world).filter(|_| !e.left_owner);
    let owning_player = e
        .owner
        .filter(|&owner| world.targets.iter().any(|t| t.id == owner && t.is_player));
    world.targets.iter().copied().filter(move |target| {
        let spared = is_arrow(e.kind)
            && target.is_player
            && owning_player.is_some_and(|owner| !(world.teams_allow_damage)(owner, target.id));
        target.id != id
            && target.aabb.intersects(&search)
            && Some(target.root) != owner_root
            && !e.pierced.contains(&target.id)
            && !spared
            && !(is_wind_charge(e.kind) && target.wind_charges_pass)
    })
}

/// Its box swept by its velocity and grown by 1: where it looks for
/// targets, and for its owner while it leaves them.
fn search_box(e: &NonLivingEntity) -> Aabb {
    e.dimensions_box(*e.position)
        .expand(e.velocity)
        .inflate(DVec3::ONE)
}

/// The root vehicle of the projectile's owner, or the owner alone when the
/// client has it unpickable.
fn owner_root(e: &NonLivingEntity, world: &TickWorld<'_>) -> Option<i32> {
    e.owner.map(|owner| {
        world
            .targets
            .iter()
            .find(|t| t.id == owner)
            .map_or(owner, |t| t.root)
    })
}

/// `Projectile.checkLeftOwner`: once nothing riding with its owner touches
/// its swept box grown by 1, it may hit them.
fn check_left_owner(e: &mut NonLivingEntity, id: i32, world: &TickWorld<'_>) {
    if e.left_owner {
        return;
    }
    let reach = search_box(e);
    e.left_owner = match owner_root(e, world) {
        None => true,
        Some(root) => !world
            .targets
            .iter()
            .any(|t| t.id != id && t.root == root && t.aabb.intersects(&reach)),
    };
}

/// `Entity.updateFluidInteraction` for water, from `baseTick`: whether the
/// box touches it, and the current that pushes a `pushed` entity.
// TODO: lava's current.
fn update_in_water(e: &mut NonLivingEntity, world: &TickWorld<'_>, pushed: bool) {
    let aabb = e.dimensions_box(*e.position);
    let water =
        crate::player::water_contact(world.chunks, world.block_state_table, world.tags, &aabb);
    e.in_water = water.height > 0.0;
    if pushed && e.in_water {
        e.velocity += water.current_impulse(e.velocity, false);
    }
}

/// `ThrowableProjectile.applyInertia`'s bubbles a tick in water.
const BUBBLES_IN_WATER: usize = 4;

/// `ThrowableProjectile.tick`, `AbstractHurtingProjectile.tick` and
/// `EyeOfEnder.tick` movement; hits are server-side.
// TODO: an eye of ender's PORTAL trail.
fn tick_thrown(
    e: &mut NonLivingEntity,
    id: i32,
    world: &TickWorld<'_>,
    particles: &mut Vec<EntityParticle>,
) {
    let in_water = e.in_water;
    if in_water && e.kind != EntityKind::EyeOfEnder {
        // `applyInertia`: four bubbles trailing the flight.
        let trail = *e.position - e.velocity * 0.25;
        for _ in 0..BUBBLES_IN_WATER {
            particles.push(EntityParticle {
                kind: ServerParticleKind::Bubble,
                pos: trail,
                velocity: e.velocity,
            });
        }
    }
    match e.kind {
        // `EyeOfEnder.tick` runs `baseTick` before it moves.
        EntityKind::EyeOfEnder => update_in_water(e, world, true),
        kind if is_hurting_projectile(kind) => {
            // A wind charge has no `accelerationPower` and an inertia of 1.
            if !is_wind_charge(kind) {
                // `accelerationPower` stays its default on the client.
                let inertia = f64::from(if in_water {
                    0.8f32
                } else if e.dangerous {
                    0.73
                } else {
                    0.95
                });
                e.velocity = (e.velocity + crate::util::java_normalize(e.velocity) * 0.1) * inertia;
            }
            rotate_towards_movement(e, 0.2);
        }
        kind => {
            let gravity = match kind {
                EntityKind::SplashPotion | EntityKind::LingeringPotion => 0.05,
                EntityKind::ExperienceBottle => 0.07,
                _ => 0.03,
            };
            if !e.no_gravity {
                e.velocity.y -= gravity;
            }
            e.velocity *= f64::from(if in_water { 0.8f32 } else { 0.99 });
        }
    }
    if e.kind == EntityKind::EyeOfEnder {
        e.position += e.velocity;
        return;
    }
    // `ProjectileUtil.getHitResultOnMoveVector`: the block on the way, then
    // the nearest entity before it.
    let from = *e.position;
    let to = block_hit(e, world, e.velocity).unwrap_or(from + e.velocity);
    let to = nearest_entity_hit(e, id, world, from, to).map_or(to, |(_, hit)| hit);
    e.position = Position::from(to);
    // `super.tick()`: `Projectile.checkLeftOwner`, then `baseTick`.
    check_left_owner(e, id, world);
    update_in_water(e, world, true);
    // `AbstractHurtingProjectile.createParticleTrail`, half a block up.
    if let Some(trail) = trail_particle(e.kind) {
        particles.push(EntityParticle::above(trail, *e.position, 0.5));
    }
}

/// `AbstractHurtingProjectile.getTrailParticle`; a wind charge has none.
fn trail_particle(kind: EntityKind) -> Option<ServerParticleKind> {
    match kind {
        EntityKind::Fireball | EntityKind::SmallFireball | EntityKind::WitherSkull => {
            Some(ServerParticleKind::Smoke)
        }
        EntityKind::DragonFireball => Some(ServerParticleKind::DragonBreath(1.0)),
        _ => None,
    }
}

/// `LlamaSpit.tick` as the client runs it: false once it touches no air or
/// water, which it discards; hits are the server's.
// TODO: its SPIT particles on spawn (`recreateFromPacket`).
fn tick_llama_spit(e: &mut NonLivingEntity, world: &TickWorld<'_>) -> bool {
    update_in_water(e, world, true);
    let movement = e.velocity;
    update_rotation(e);
    if e.in_water || touches_no_air(e, world) {
        return false;
    }
    e.velocity = movement * f64::from(0.99f32);
    if !e.no_gravity {
        e.velocity.y -= LLAMA_SPIT_GRAVITY;
    }
    e.position += movement;
    true
}

/// `level.findBlocksIn(box).filterState(isAir).noneMatched()`: every block
/// the entity's box touches is solid or fluid.
fn touches_no_air(e: &NonLivingEntity, world: &TickWorld<'_>) -> bool {
    let aabb = e.dimensions_box(*e.position);
    let (min, max) = (
        BlockPos::containing(aabb.min),
        BlockPos::containing(aabb.max),
    );
    let is_air = |x, y, z| {
        let state = world.chunks.get_block_state(x, y, z);
        world.block_state_table.block_state_data(state).is_air()
    };
    !(min.x..=max.x)
        .flat_map(|x| (min.y..=max.y).flat_map(move |y| (min.z..=max.z).map(move |z| (x, y, z))))
        .any(|(x, y, z)| is_air(x, y, z))
}

/// `EvokerFangs.tick` on the client: once the bite started, its life counts
/// down, throwing crits on the way.
fn tick_evoker_fangs(e: &mut NonLivingEntity, particles: &mut Vec<EntityParticle>) {
    if !e.fangs_attacking {
        return;
    }
    e.fangs_life_ticks -= 1;
    if e.fangs_life_ticks != FANGS_ATTACK_TRIGGER_TICKS {
        return;
    }
    let half_width = f64::from(EntityDimensions::of(e.kind).width) * 0.5;
    let spread = |by: f64| (fastrand::f64() * 2.0 - 1.0) * by;
    for _ in 0..FANGS_CRITS {
        particles.push(EntityParticle {
            kind: ServerParticleKind::Crit,
            pos: *e.position
                + DVec3::new(
                    spread(half_width),
                    1.05 + fastrand::f64(),
                    spread(half_width),
                ),
            velocity: DVec3::new(spread(0.3), 0.3 + fastrand::f64() * 0.3, spread(0.3)),
        });
    }
}

/// `OminousItemSpawner.addParticles`: one to three particles flying in from
/// around it.
fn add_ominous_spawning(at: DVec3, particles: &mut Vec<EntityParticle>) {
    let spread = || OMINOUS_SPAWN_SPREAD * (next_gaussian() - next_gaussian());
    for _ in 0..fastrand::u32(1..=3) {
        particles.push(EntityParticle {
            kind: ServerParticleKind::OminousSpawning,
            pos: at,
            velocity: DVec3::new(spread(), spread(), spread()),
        });
    }
}

/// `ShulkerBullet.tick` on the client: it drifts along its velocity, turns
/// halfway towards it and leaves an `END_ROD` where it was; homing and hits
/// are server-side.
fn tick_shulker_bullet(e: &mut NonLivingEntity, particles: &mut Vec<EntityParticle>) {
    let movement = e.velocity;
    e.position += movement;
    rotate_towards_movement(e, 0.5);
    particles.push(EntityParticle::above(
        ServerParticleKind::EndRod,
        *e.position - movement,
        0.15,
    ));
}

/// `ProjectileUtil.rotateTowardsMovement`.
fn rotate_towards_movement(e: &mut NonLivingEntity, speed: f32) {
    let movement = e.velocity;
    if movement.length_squared() == 0.0 {
        return;
    }
    let y_rot = atan2_degrees(movement.z, movement.x) + 90.0;
    let x_rot = atan2_degrees(movement.x.hypot(movement.z), movement.y) - 90.0;
    e.prev_x_rot = wrap_towards(e.prev_x_rot, x_rot);
    e.prev_y_rot = wrap_towards(e.prev_y_rot, y_rot);
    e.x_rot = glam::FloatExt::lerp(e.prev_x_rot, x_rot, speed);
    e.y_rot = glam::FloatExt::lerp(e.prev_y_rot, y_rot, speed);
}

/// `FireworkRocketEntity.tick`'s free flight; an attached rocket isn't drawn.
// TODO: its FIREWORK spark trail.
fn tick_firework(e: &mut NonLivingEntity, world: &TickWorld<'_>) {
    // `baseTick` runs first.
    update_in_water(e, world, true);
    if e.attached_to.is_some() {
        return;
    }
    if !e.shot_at_angle {
        let acceleration = if e.horizontal_collision { 1.0 } else { 1.15 };
        e.velocity = DVec3::new(
            e.velocity.x * acceleration,
            e.velocity.y + 0.04,
            e.velocity.z * acceleration,
        );
    }
    let movement = e.velocity;
    let (delta, on_ground) = move_with_collision(e, world, 0.25, movement);
    e.position += delta;
    // `Entity.move` updates it only for an asked vertical move.
    if movement.y.abs() > 0.0 {
        e.on_ground = on_ground;
    }
    let (x_collision, z_collision) = horizontal_collisions(movement, delta);
    e.horizontal_collision = x_collision || z_collision;
    e.velocity = movement;
    update_rotation(e);
}

/// `Projectile.updateRotation`.
fn update_rotation(e: &mut NonLivingEntity) {
    let (x_rot, y_rot) = movement_angles(e.velocity);
    e.x_rot = lerp_rotation(e.prev_x_rot, x_rot);
    e.y_rot = lerp_rotation(e.prev_y_rot, y_rot);
}

/// `Entity.move`'s `xCollision` and `zCollision`: the asked `movement` was
/// cut short on that axis.
fn horizontal_collisions(movement: DVec3, delta: DVec3) -> (bool, bool) {
    (
        !mth_equal(delta.x, movement.x),
        !mth_equal(delta.z, movement.z),
    )
}

/// `CollisionContext.of` for one of these entities, which never descends.
fn projectile_context(e: &NonLivingEntity) -> CollisionContext {
    CollisionContext::entity(e.position.y, false, false)
}

/// `Entity.move(SELF)`'s block collision for a box `size` wide and tall,
/// standing on the entity's position.
fn move_with_collision(
    e: &NonLivingEntity,
    world: &TickWorld<'_>,
    size: f64,
    movement: DVec3,
) -> (DVec3, bool) {
    let aabb = Aabb::from_center(*e.position, size / 2.0, size / 2.0);
    let ctx = projectile_context(e);
    resolve_collision(
        world.collision(),
        aabb,
        movement.into(),
        0.0,
        e.on_ground,
        &ctx,
    )
}

/// `Entity.move(SELF)` along the entity's velocity for one `size` wide and
/// tall, which the client doesn't own.
fn move_self(e: &mut NonLivingEntity, world: &TickWorld<'_>, size: f64) {
    let movement = e.velocity;
    let (delta, _) = move_with_collision(e, world, size, movement);
    e.position += delta;
    if let Some(target) = e.interpolation.as_mut() {
        // `AbstractInterpolationHandler.applyPredictedMovement`.
        target.position += delta;
    }
    // `Entity.move`, whose `delta` is the asked movement (`movement` here):
    // the vertical state only updates when it asked to move vertically, as
    // the client isn't authoritative.
    let moved_vertically = movement.y.abs() > 0.0;
    if moved_vertically {
        e.vertical_collision = delta.y != movement.y;
        e.vertical_collision_below = e.vertical_collision && movement.y < 0.0;
        e.on_ground = e.vertical_collision_below;
    }
    let (x_collision, z_collision) = horizontal_collisions(movement, delta);
    // `restituteMovementAfterCollisions`: neither bounces off walls.
    // TODO: a bouncy block's restitution (`getBlockBounciness`) under it.
    if moved_vertically && e.vertical_collision || x_collision || z_collision {
        if x_collision {
            e.velocity.x = 0.0;
        }
        if z_collision {
            e.velocity.z = 0.0;
        }
        if e.vertical_collision {
            e.velocity.y = 0.0;
        }
    }
}

/// The fall lit TNT and falling blocks share: `applyGravity`, `move(SELF)`
/// and the air drag.
// TODO: `applyEffectsFromBlocks` between the move and the drag.
fn fall(e: &mut NonLivingEntity, world: &TickWorld<'_>) {
    if !e.no_gravity {
        e.velocity.y -= 0.04;
    }
    move_self(e, world, f64::from(EntityDimensions::of(e.kind).width));
    e.velocity *= f64::from(0.98f32);
}

/// `FallingBlockEntity.tick` as the client runs it: landing is the
/// server's. False for a block of air, which it discards.
fn tick_falling_block(e: &mut NonLivingEntity, world: &TickWorld<'_>) -> bool {
    let table = world.block_state_table;
    let state = e.block_state.and_then(|id| table.try_state(id));
    if state.is_none_or(|state| table.block_state_data(state).is_air()) {
        return false;
    }
    fall(e, world);
    true
}

/// `PrimedTnt.tick` as the client runs it; false once the fuse is spent,
/// when the client discards it. A TNT that lives on asks for a `SMOKE`
/// particle half a block above it, pushed to `particles`.
fn tick_tnt(
    e: &mut NonLivingEntity,
    world: &TickWorld<'_>,
    particles: &mut Vec<EntityParticle>,
) -> bool {
    fall(e, world);
    if e.on_ground {
        e.velocity *= DVec3::new(0.7, -0.5, 0.7);
    }
    e.fuse -= 1;
    if e.fuse <= 0 {
        return false;
    }
    update_in_water(e, world, true);
    particles.push(EntityParticle::above(
        ServerParticleKind::Smoke,
        *e.position,
        0.5,
    ));
    true
}

/// `LeashFenceKnotEntity.recalculateBoundingBox`'s position for a knot on
/// `block`: the middle of it, `KNOT_OFFSET_Y` up.
fn knot_position(block: BlockPos) -> DVec3 {
    block.corner() + DVec3::new(0.5, KNOT_OFFSET_Y, 0.5)
}

/// `AbstractMinecart.tick` and its subclasses' as the client runs it: the
/// hurt countdowns, a lit furnace's `LARGE_SMOKE` and a primed TNT's `SMOKE`;
/// the movement is the server's.
fn tick_minecart(
    e: &mut NonLivingEntity,
    world: &TickWorld<'_>,
    particles: &mut Vec<EntityParticle>,
) {
    e.minecart.hurt.tick();
    if let Some(lerp) = e.minecart.lerp.as_mut() {
        // `NewMinecartBehavior.tick`'s client branch.
        if let Some(cart) = lerp.tick(*e.position, e.velocity, e.y_rot, e.x_rot) {
            e.position = cart.position.into();
            e.velocity = cart.movement;
            e.x_rot = cart.x_rot;
            e.y_rot = cart.y_rot;
        }
        e.minecart.on_rails = is_on_rails(world.chunks, world.block_state_table, *e.position);
    } else if e.interpolation.is_none() {
        // `OldMinecartBehavior.tick`, once no interpolation is left.
        e.x_rot %= 360.0;
        e.y_rot %= 360.0;
    }
    match e.kind {
        EntityKind::FurnaceMinecart if e.minecart.has_fuel && fastrand::i32(0..4) == 0 => {
            particles.push(EntityParticle::above(
                ServerParticleKind::LargeSmoke,
                *e.position,
                FURNACE_SMOKE_HEIGHT,
            ));
        }
        EntityKind::TntMinecart if e.fuse > 0 => {
            e.fuse -= 1;
            particles.push(EntityParticle::above(
                ServerParticleKind::Smoke,
                *e.position,
                TNT_SMOKE_HEIGHT,
            ));
        }
        _ => {}
    }
}

/// `LightningBolt.tick` as the client runs it. False once its last flash has
/// faded.
fn tick_lightning(
    id: i32,
    e: &mut NonLivingEntity,
    strikes: &mut Vec<(i32, Position)>,
    sky_flash: &mut bool,
) -> bool {
    let Some(bolt) = &mut e.lightning else {
        return true;
    };
    if bolt.life == LIGHTNING_START_LIFE {
        strikes.push((id, e.position));
    }
    bolt.life -= 1;
    if bolt.life < 0 {
        if bolt.flashes == 0 {
            return false;
        }
        if bolt.life < -fastrand::i32(0..10) {
            bolt.flashes -= 1;
            bolt.life = 1;
            bolt.seed = fastrand::i64(..);
        }
    }
    if bolt.life >= 0 {
        *sky_flash = true;
    }
    true
}

/// `ExperienceOrb.tick` as the client runs it: merging, unsticking and
/// pickup are server-side.
fn tick_orb(e: &mut NonLivingEntity, world: &TickWorld<'_>) {
    const GRAVITY: f64 = 0.03;
    const SIZE: f64 = 0.5;
    if e.first_tick {
        return;
    }
    let aabb = Aabb::from_center(*e.position, SIZE / 2.0, SIZE / 2.0);
    let colliding = !crate::physics::collision::no_collision(
        world.collision(),
        &aabb,
        &CollisionContext::EMPTY,
    );
    // `super.tick()`: `baseTick`.
    update_in_water(e, world, true);
    let eye = *e.position + DVec3::Y * f64::from(EntityDimensions::eye_height(e.kind));
    if crate::player::eye_in_water(world.chunks, world.block_state_table, eye) {
        // `setUnderwaterMovement`.
        e.velocity = DVec3::new(
            e.velocity.x * f64::from(0.99f32),
            (e.velocity.y + f64::from(5.0e-4f32)).min(f64::from(0.06f32)),
            e.velocity.z * f64::from(0.99f32),
        );
    } else if !colliding && !e.no_gravity {
        e.velocity.y -= GRAVITY;
    }
    // TODO: the lava hop (`random.nextFloat() - random.nextFloat()`).
    // `followNearbyPlayer`: keep the followed player until it turns
    // spectator or leaves 8 blocks, then take the nearest living one.
    let distance = |p: &OrbTarget| p.position.distance_squared(*e.position);
    let followed = e
        .following_player
        .and_then(|id| world.players.iter().find(|p| p.id == id))
        .filter(|p| distance(p) <= 64.0)
        .or_else(|| {
            world
                .players
                .iter()
                .filter(|p| distance(p) < 64.0)
                .min_by(|a, b| distance(a).total_cmp(&distance(b)))
                .filter(|p| !p.dead)
        });
    e.following_player = followed.map(|p| p.id);
    if let Some(player) = followed {
        let delta = player.position + DVec3::Y * (player.eye_height / 2.0) - *e.position;
        let power = 1.0 - delta.length() / 8.0;
        e.velocity += crate::util::java_normalize(delta) * (power * power * 0.1);
    }
    let fall_speed = e.velocity.y;
    move_self(e, world, SIZE);
    // TODO: per-block friction (ice, slime); vanilla multiplies by the block
    // below's, 0.6 by default.
    let friction = f64::from(if e.on_ground { 0.98f32 * 0.6 } else { 0.98 });
    e.velocity *= friction;
    // `getGravity()` is 0 for a weightless orb.
    let gravity = if e.no_gravity { 0.0 } else { GRAVITY };
    if e.vertical_collision_below && fall_speed < -gravity {
        e.velocity.y = -fall_speed * 0.4;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lightning_thunders_once_flashes_the_sky_and_fades() {
        let chunks = ChunkStore::with_origin_chunk();
        let world = quiet_world(&chunks);
        let mut store = spawn(EntityKind::LightningBolt, DVec3::new(0.5, 64.0, 0.5), 0);
        assert!(store.tick(&world).is_empty());
        let strikes = store.take_strikes();
        assert_eq!(strikes.iter().map(|&(id, _)| id).collect::<Vec<_>>(), [1]);
        assert!(store.take_sky_flash());
        assert!(store.tick(&world).is_empty());
        assert!(store.take_strikes().is_empty());
        assert!(store.take_sky_flash());
        let mut ticks = 2;
        while store.contains(1) {
            store.tick(&world);
            ticks += 1;
            assert!(ticks < 200, "the bolt never faded");
        }
    }

    #[test]
    fn a_leash_knot_sits_on_its_block_at_its_offset() {
        let mut store = spawn(EntityKind::LeashKnot, DVec3::new(3.0, 64.0, -2.0), 0);
        let knot = store.get(1).unwrap();
        assert_eq!(*knot.position, DVec3::new(3.5, 64.375, -1.5));
        let aabb = knot.bounding_box().unwrap();
        assert_eq!(aabb.min, DVec3::new(3.5 - 0.1875, 64.375, -1.5 - 0.1875));
        assert_eq!(aabb.max, DVec3::new(3.5 + 0.1875, 64.875, -1.5 + 0.1875));
        assert!(knot.is_pickable());
        let pick = knot.pick_box().unwrap();
        assert_eq!((pick.min, pick.max), (aabb.min, aabb.max));
        store.teleport(1, Position::from(DVec3::new(5.0, 70.0, 5.0)), None);
        assert_eq!(
            *store.get(1).unwrap().position,
            DVec3::new(5.5, 70.375, 5.5)
        );
    }

    #[test]
    fn lit_tnt_falls_with_drag_and_settles_on_the_ground() {
        let chunks = stone_at(0, 63, 0);
        let world = quiet_world(&chunks);
        let mut store = spawn(EntityKind::Tnt, DVec3::new(0.5, 64.5, 0.5), 0);
        store.tick(&world);
        let tnt = store.get(1).unwrap();
        // Gravity moves it, then air drag slows it.
        assert_eq!(tnt.position.y, 64.5 - 0.04);
        assert_eq!(tnt.velocity.y, -0.04 * f64::from(0.98f32));
        for _ in 0..20 {
            store.tick(&world);
        }
        let tnt = store.get(1).unwrap();
        assert_eq!(tnt.position.y, 64.0);
        assert_eq!(tnt.velocity, DVec3::ZERO);
    }

    #[test]
    fn a_falling_block_keeps_its_block_and_start_and_falls() {
        let chunks = ChunkStore::with_origin_chunk();
        let world = quiet_world(&chunks);
        let sand = BlockStateTable::native().find_state("sand", &[]);
        let at = DVec3::new(2.5, 70.0, 3.5);
        let mut store = spawn(EntityKind::FallingBlock, at, i32::from(sand.id()));
        let block = store.get(1).unwrap();
        assert_eq!(block.block_state, Some(u32::from(sand.id())));
        assert_eq!(block.start_pos, BlockPos::new(2, 70, 3));
        assert!(store.tick(&world).is_empty());
        let block = store.get(1).unwrap();
        assert_eq!(block.position.y, 70.0 - 0.04);
        assert_eq!(block.velocity.y, -0.04 * f64::from(0.98f32));
    }

    #[test]
    fn a_falling_block_of_air_is_discarded() {
        let chunks = ChunkStore::with_origin_chunk();
        let world = quiet_world(&chunks);
        let mut store = spawn(EntityKind::FallingBlock, DVec3::new(0.5, 70.0, 0.5), 0);
        assert_eq!(store.tick(&world), [1]);
    }

    #[test]
    fn lit_tnt_is_discarded_once_its_fuse_is_spent() {
        let chunks = ChunkStore::with_origin_chunk();
        let world = quiet_world(&chunks);
        let mut store = spawn(EntityKind::Tnt, DVec3::new(0.5, 64.0, 0.5), 0);
        assert_eq!(store.get(1).unwrap().fuse, 80);
        store.apply_entity_data(1, 8, MetaValue::Int(2));
        store.apply_entity_data(1, 9, MetaValue::BlockState(1));
        assert_eq!(store.get(1).unwrap().block_state, Some(1));
        assert!(store.tick(&world).is_empty());
        assert_eq!(store.get(1).unwrap().fuse, 1);
        assert_eq!(store.tick(&world), [1]);
        assert!(!store.contains(1));
    }

    /// `PrimedTnt.tick`: a smoke particle half a block above it each tick
    /// the fuse lasts, none on the tick it is spent.
    #[test]
    fn lit_tnt_smokes_half_a_block_above_itself_until_its_last_tick() {
        let chunks = ChunkStore::with_origin_chunk();
        let world = quiet_world(&chunks);
        let mut store = spawn(EntityKind::Tnt, DVec3::new(0.5, 64.0, 0.5), 0);
        store.apply_entity_data(1, 8, MetaValue::Int(3));
        for _ in 0..2 {
            store.tick(&world);
            let at = store.get(1).unwrap().position;
            assert_eq!(
                store.take_particles(),
                [EntityParticle::above(ServerParticleKind::Smoke, *at, 0.5)]
            );
        }
        assert_eq!(store.tick(&world), [1]);
        assert!(store.take_particles().is_empty());
    }

    /// `createParticleTrail`: a fireball's smoke and a dragon fireball's breath
    /// half a block above where it flew to, and a wind charge's none.
    #[test]
    fn hurting_projectiles_trail_their_particle_and_a_wind_charge_none() {
        let chunks = ChunkStore::with_origin_chunk();
        let world = quiet_world(&chunks);
        for (kind, trail) in [
            (EntityKind::Fireball, ServerParticleKind::Smoke),
            (
                EntityKind::DragonFireball,
                ServerParticleKind::DragonBreath(1.0),
            ),
        ] {
            let mut store = spawn(kind, DVec3::new(0.5, 70.0, 0.5), 0);
            store.tick(&world);
            let at = store.get(1).unwrap().position;
            assert_eq!(
                store.take_particles(),
                [EntityParticle::above(trail, *at, 0.5)]
            );
        }
        let mut store = spawn(EntityKind::WindCharge, DVec3::new(0.5, 70.0, 0.5), 0);
        store.tick(&world);
        assert!(store.take_particles().is_empty());
    }

    /// `AbstractHurtingProjectile.tick`: a fireball burns from its first tick
    /// without the server's flag; a dragon fireball never does.
    #[test]
    fn a_fireball_lights_itself_and_a_dragon_fireball_does_not() {
        let chunks = ChunkStore::with_origin_chunk();
        let world = quiet_world(&chunks);
        for (kind, burns) in [
            (EntityKind::SmallFireball, true),
            (EntityKind::DragonFireball, false),
        ] {
            let mut store = spawn(kind, DVec3::new(0.5, 70.0, 0.5), 0);
            assert!(!store.get(1).unwrap().is_on_fire());
            store.tick(&world);
            assert_eq!(store.get(1).unwrap().is_on_fire(), burns);
        }
    }

    /// `applyInertia`: four bubbles a tick from the second one in water,
    /// trailing the flight.
    #[test]
    fn a_projectile_in_water_trails_four_bubbles() {
        let chunks = ChunkStore::with_origin_chunk();
        let table = BlockStateTable::native();
        let water = table.find_state("water", &[]);
        chunks.set_block_state(0, 70, 0, water, table);
        let world = quiet_world(&chunks);
        let mut store = spawn(EntityKind::WindCharge, DVec3::new(0.5, 70.2, 0.5), 0);
        store.tick(&world);
        assert!(store.take_particles().is_empty());
        store.tick(&world);
        let bubbles = store.take_particles();
        assert_eq!(bubbles.len(), BUBBLES_IN_WATER);
        assert!(bubbles.iter().all(|p| p.kind == ServerParticleKind::Bubble));
    }

    /// `hitTargetsOrDeflectSelf`: an arrow that meets a breeze is deflected
    /// (by the server): it neither hits nor stops.
    #[test]
    fn an_arrow_a_breeze_deflects_neither_hits_nor_stops() {
        let chunks = ChunkStore::with_origin_chunk();
        let frame = [HitTarget {
            takes_arrow: true,
            deflects_arrows: true,
            ..pig_at(3, 2.0)
        }];
        let world = TickWorld {
            targets: &frame,
            ..quiet_world(&chunks)
        };
        let mut store = flying(EntityKind::Arrow, 1);
        assert!(store.tick(&world).is_empty());
        assert!(store.contains(1));
        assert!(!store.get(1).unwrap().in_ground);
    }

    /// `AbstractMinecart.animateHurt` flips the direction and starts the
    /// wobble, which ticks down with its damage.
    #[test]
    fn a_hurt_minecart_wobbles_then_settles() {
        let chunks = ChunkStore::with_origin_chunk();
        let world = quiet_world(&chunks);
        let mut store = spawn(EntityKind::Minecart, DVec3::new(0.5, 64.0, 0.5), 0);
        store.animate_hurt(1);
        let cart = &store.get(1).unwrap().minecart;
        assert_eq!((cart.hurt.time, cart.hurt.dir), (10, -1));
        store.tick(&world);
        assert_eq!(store.get(1).unwrap().minecart.hurt.time, 9);
        for _ in 0..9 {
            store.tick(&world);
        }
        assert_eq!(store.get(1).unwrap().minecart.hurt.time, 0);
    }

    /// `MinecartTNT.handleEntityEvent` primes the fuse, which then smokes
    /// half a block above the cart each tick it lasts.
    #[test]
    fn a_primed_tnt_minecart_counts_down_and_smokes() {
        let chunks = ChunkStore::with_origin_chunk();
        let world = quiet_world(&chunks);
        let mut store = spawn(EntityKind::TntMinecart, DVec3::new(0.5, 64.0, 0.5), 0);
        store.tick(&world);
        assert_eq!(store.get(1).unwrap().fuse, -1);
        assert!(store.take_particles().is_empty());
        store.handle_event(1, PRIME_FUSE_EVENT);
        assert_eq!(store.get(1).unwrap().fuse, PRIMED_FUSE);
        store.tick(&world);
        let at = store.get(1).unwrap().position;
        assert_eq!(store.get(1).unwrap().fuse, PRIMED_FUSE - 1);
        assert_eq!(
            store.take_particles(),
            [EntityParticle::above(ServerParticleKind::Smoke, *at, 0.5)]
        );
    }

    /// `MinecartFurnace.tick`: a lit one puffs `LARGE_SMOKE` 0.8 above
    /// itself now and then, a dark one never does.
    #[test]
    fn a_fuelled_furnace_minecart_puffs_large_smoke() {
        let chunks = ChunkStore::with_origin_chunk();
        let world = quiet_world(&chunks);
        let mut store = spawn(EntityKind::FurnaceMinecart, DVec3::new(0.5, 64.0, 0.5), 0);
        for _ in 0..200 {
            store.tick(&world);
        }
        assert!(store.take_particles().is_empty());
        store.apply_entity_data(1, 13, MetaValue::Bool(true));
        for _ in 0..200 {
            store.tick(&world);
        }
        let puffs = store.take_particles();
        assert!(!puffs.is_empty() && puffs.len() < 200);
        let at = store.get(1).unwrap().position;
        let puff = EntityParticle::above(ServerParticleKind::LargeSmoke, *at, 0.8);
        assert!(puffs.iter().all(|p| *p == puff));
    }

    /// A move turns a minecart over three ticks, the way it moves.
    #[test]
    fn a_minecart_eases_into_its_new_heading() {
        let chunks = ChunkStore::with_origin_chunk();
        let world = quiet_world(&chunks);
        let mut store = spawn(EntityKind::Minecart, DVec3::new(0.5, 64.0, 0.5), 0);
        store.rotate(1, 90.0, 0.0, true);
        store.tick(&world);
        assert!((store.get(1).unwrap().y_rot - 30.0).abs() < 1e-3);
        store.tick(&world);
        store.tick(&world);
        assert!((store.get(1).unwrap().y_rot - 90.0).abs() < 1e-3);
    }

    /// Once settled, a heading past a full turn is wrapped.
    #[test]
    fn a_settled_minecart_keeps_its_heading_within_a_turn() {
        let chunks = ChunkStore::with_origin_chunk();
        let world = quiet_world(&chunks);
        let mut store = spawn(EntityKind::Minecart, DVec3::new(0.5, 64.0, 0.5), 0);
        store.rotate(1, 400.0, 0.0, true);
        for _ in 0..3 {
            store.tick(&world);
        }
        assert!((store.get(1).unwrap().y_rot - 40.0).abs() < 1e-3);
    }

    /// `AbstractMinecart.getPassengerAttachmentPoint` lowers a villager's
    /// seat to the cart's origin.
    #[test]
    fn a_minecart_seats_a_villager_lower() {
        let store = spawn(EntityKind::Minecart, DVec3::ZERO, 0);
        let cart = store.get(1).unwrap();
        assert_eq!(
            cart.passenger_attachment(0, EntityKind::Villager),
            DVec3::ZERO
        );
        assert_eq!(
            cart.passenger_attachment(0, EntityKind::Player),
            DVec3::new(0.0, 0.1875, 0.0)
        );
    }

    #[test]
    fn llama_spit_moves_then_slows_and_falls() {
        let chunks = ChunkStore::with_origin_chunk();
        let start = DVec3::new(5.5, 70.0, 5.5);
        let motion = DVec3::new(0.3, 0.2, 0.0);
        let mut store = spawn(EntityKind::LlamaSpit, start, 0);
        store.set_motion(1, motion);
        assert!(store.tick(&quiet_world(&chunks)).is_empty());
        let spit = store.get(1).unwrap();
        assert_eq!(*spit.position, start + motion);
        let drag = f64::from(0.99f32);
        assert_eq!(spit.velocity, motion * drag - DVec3::Y * 0.06);
        assert!((spit.y_rot - 90.0 / 5.0).abs() < 1e-4);
    }

    #[test]
    fn llama_spit_is_discarded_in_water_or_out_of_air() {
        let ticks_on = |chunks: &ChunkStore, x| {
            let mut store = spawn(EntityKind::LlamaSpit, DVec3::new(x, 64.3, 5.5), 0);
            store.tick(&quiet_world(chunks)).is_empty()
        };
        let (inside, half_in_air) = (5.5, 5.0);
        let stone = stone_at(5, 64, 5);
        assert!(!ticks_on(&stone, inside));
        assert!(ticks_on(&stone, half_in_air));
        assert!(!ticks_on(&block_at("water", 5, 64, 5), half_in_air));
    }

    /// `ShulkerBullet.tick`: it moves by its velocity, turns halfway towards
    /// it, and asks for an `END_ROD` where it was, a little above.
    #[test]
    fn a_shulker_bullet_drifts_turns_and_leaves_a_spark() {
        let chunks = ChunkStore::with_origin_chunk();
        let world = quiet_world(&chunks);
        let start = DVec3::new(0.5, 64.0, 0.5);
        let mut store = spawn(EntityKind::ShulkerBullet, start, 0);
        store.set_motion(1, DVec3::new(0.0, 0.0, 0.15));
        store.tick(&world);
        let e = store.get(1).unwrap();
        assert!((e.position.z - 0.65).abs() < 1e-9);
        // Yaw 180 is a half turn from 0, so the previous one wraps to 360.
        assert_eq!(e.y_rot, 270.0);
        assert!(e.x_rot.abs() < 1e-4);
        assert_eq!(
            store.take_particles(),
            [EntityParticle::above(
                ServerParticleKind::EndRod,
                start,
                0.15
            )]
        );
    }

    /// `ShulkerBullet.hurtClient`: an arrow that hits a bullet is spent.
    #[test]
    fn a_shulker_bullet_takes_the_hit() {
        let store = spawn(EntityKind::ShulkerBullet, DVec3::ZERO, 0);
        assert!(store.get(1).unwrap().hurt_client());
        let store = spawn(EntityKind::Tnt, DVec3::ZERO, 0);
        assert!(!store.get(1).unwrap().hurt_client());
    }

    /// `VehicleEntity.hurtClient`: an arrow that hits a minecart is spent.
    #[test]
    fn a_minecart_takes_the_hit() {
        let store = spawn(EntityKind::ChestMinecart, DVec3::ZERO, 0);
        assert!(store.get(1).unwrap().hurt_client());
    }

    /// `PrimedTnt.isPickable` and `FallingBlockEntity.isPickable`: both can be
    /// aimed at, by their plain box.
    #[test]
    fn lit_tnt_and_falling_blocks_are_pickable() {
        for kind in [EntityKind::Tnt, EntityKind::FallingBlock] {
            let store = spawn(kind, DVec3::new(0.5, 64.0, 0.5), 0);
            let e = store.get(1).unwrap();
            assert!(e.is_pickable());
            let pick = e.pick_box().unwrap();
            let own = e.dimensions_box(*e.position);
            assert_eq!((pick.min, pick.max), (own.min, own.max));
        }
    }

    /// The origin chunk with one block.
    fn block_at(name: &str, x: i32, y: i32, z: i32) -> ChunkStore {
        let chunks = ChunkStore::with_origin_chunk();
        let table = BlockStateTable::native();
        chunks.set_block_state(x, y, z, table.find_state(name, &[]), table);
        chunks
    }

    fn stone_at(x: i32, y: i32, z: i32) -> ChunkStore {
        block_at("stone", x, y, z)
    }

    /// A tick world on `chunks` with no players or owners.
    fn quiet_world(chunks: &ChunkStore) -> TickWorld<'_> {
        TickWorld {
            chunks,
            block_state_table: BlockStateTable::native(),
            tags: BlockTags::empty(),
            players: &[],
            owner_of: &|_| None,
            pickup_target_of: &|_| None,
            targets: &[],
            teams_allow_damage: &|_, _| true,
            game_time: 0,
        }
    }

    /// A pig-sized target standing at `x`, 64, 0.5.
    fn pig_at(id: i32, x: f64) -> HitTarget {
        let position = DVec3::new(x, 64.0, 0.5);
        HitTarget {
            id,
            position,
            aabb: Aabb::from_center(position, 0.45, 0.45),
            root: id,
            is_player: false,
            takes_arrow: false,
            deflects_arrows: false,
            wind_charges_pass: false,
        }
    }

    /// A projectile `kind` at 0.5, 64.5, 0.5 heading +x at 2 blocks a
    /// tick, owned by entity 7, on its `tick`th tick.
    fn flying(kind: EntityKind, tick: u32) -> NonLivingStore {
        let mut store = spawn(kind, DVec3::new(0.5, 64.5, 0.5), 0);
        let e = store.entities.get_mut(&1).unwrap();
        e.velocity = DVec3::new(2.0, 0.0, 0.0);
        e.no_gravity = true;
        e.first_tick = false;
        e.tick_count = tick;
        e.owner = Some(7);
        store
    }

    /// An interaction is picked by the box its data sizes, standing on its
    /// position, and no projectile hits it.
    #[test]
    fn an_interaction_is_picked_by_its_data_size() {
        let mut store = spawn(EntityKind::Interaction, DVec3::new(0.5, 64.0, 0.5), 0);
        store.apply_entity_data(1, 8, MetaValue::Float(3.0));
        store.apply_entity_data(1, 9, MetaValue::Float(2.0));
        let interaction = store.get(1).unwrap();
        let pick = interaction.pick_box().unwrap();
        assert_eq!(pick.min, DVec3::new(-1.0, 64.0, -1.0));
        assert_eq!(pick.max, DVec3::new(2.0, 66.0, 2.0));
        assert!(interaction.is_pickable());
        assert!(!interaction.can_be_hit_by_projectile());
    }

    /// Under `minecart_improvements` a teleport snaps the cart, and the
    /// server's steps wait for the cart's tick.
    #[test]
    fn an_experimental_cart_snaps_a_teleport() {
        let mut store = NonLivingStore::new();
        store.set_experimental_minecarts(true);
        store.spawn(
            1,
            EntityKind::Minecart,
            uuid::Uuid::nil(),
            DVec3::ZERO.into(),
            DVec3::ZERO,
            0.0,
            0.0,
            0,
        );
        store.teleport(1, DVec3::new(10.0, 0.0, 0.0).into(), None);
        assert_eq!(store.get(1).unwrap().position.x, 10.0);
        assert_eq!(store.get(1).unwrap().interpolation, None);
        store.add_minecart_steps(
            1,
            &[MinecartStep {
                position: DVec3::new(11.0, 0.0, 0.0),
                movement: DVec3::ZERO,
                y_rot: 0.0,
                x_rot: 0.0,
                weight: 1.0,
            }],
        );
        let lerp = store.get(1).unwrap().minecart.lerp.clone().unwrap();
        assert!(!lerp.has_lerp());
    }

    /// An interaction seats its passengers at its feet until a pose or size
    /// arrives, then on its height.
    #[test]
    fn an_interaction_seats_on_its_height_once_sized() {
        let mut store = spawn(EntityKind::Interaction, DVec3::ZERO, 0);
        let seat = |store: &NonLivingStore| {
            store
                .get(1)
                .unwrap()
                .passenger_attachment(0, EntityKind::Player)
        };
        assert_eq!(seat(&store), DVec3::ZERO);
        store.set_pose(1);
        assert_eq!(seat(&store), DVec3::Y);
        store.apply_entity_data(1, 9, MetaValue::Float(2.0));
        assert_eq!(seat(&store), DVec3::Y * 2.0);
    }

    fn spawn(kind: EntityKind, at: DVec3, data: i32) -> NonLivingStore {
        let mut store = NonLivingStore::new();
        store.spawn(
            1,
            kind,
            uuid::Uuid::nil(),
            Position::from(at),
            DVec3::ZERO,
            0.0,
            0.0,
            data,
        );
        store
    }

    /// `AbstractWindCharge.canHitEntity`: a wind charge flies on through
    /// another charge or an end crystal, and stops at anything else.
    #[test]
    fn a_wind_charge_passes_other_charges() {
        let chunks = ChunkStore::with_origin_chunk();
        let x_after = |wind_charges_pass| {
            let frame = [HitTarget {
                wind_charges_pass,
                ..pig_at(3, 2.0)
            }];
            let world = TickWorld {
                targets: &frame,
                ..quiet_world(&chunks)
            };
            let mut store = flying(EntityKind::WindCharge, 1);
            store.tick(&world);
            store.get(1).unwrap().position.x
        };
        assert_eq!(x_after(true), 2.5);
        assert!(x_after(false) < 2.0);
    }

    /// A wind charge is tracked, redirectable, and its box hangs 0.15 below
    /// its position; the pick box grows by 1.
    #[test]
    fn a_wind_charge_is_picked_by_its_dropped_box() {
        for kind in [EntityKind::WindCharge, EntityKind::BreezeWindCharge] {
            assert!(is_non_living(kind));
            let store = spawn(kind, DVec3::new(0.5, 64.0, 0.5), 0);
            let charge = store.get(1).unwrap();
            assert!(charge.is_pickable());
            let aabb = charge.dimensions_box(*charge.position);
            assert!((aabb.min.y - 63.85).abs() < 1e-6);
            assert!((aabb.max.y - aabb.min.y - 0.3125).abs() < 1e-6);
            let pick = charge.pick_box().unwrap();
            assert!((pick.min.x - (0.5 - 0.15625 - 1.0)).abs() < 1e-6);
        }
    }

    /// A crystal is picked by its own 2x2 box, takes its beam target and
    /// base from its data, and starts its time in [0, 100000).
    #[test]
    fn end_crystal_picks_and_syncs() {
        let mut store = spawn(EntityKind::EndCrystal, DVec3::new(0.5, 4.0, 0.5), 0);
        let crystal = store.get(1).unwrap();
        assert!(crystal.is_pickable());
        let pick = crystal.pick_box().unwrap();
        assert_eq!(
            (pick.min, pick.max),
            (DVec3::new(-0.5, 4.0, -0.5), DVec3::new(1.5, 6.0, 1.5))
        );
        let start = crystal.crystal_time;
        assert!((0..100_000).contains(&start));
        let target = BlockPos::new(1, 2, 3);
        store.apply_entity_data(1, 8, MetaValue::OptionalBlockPos(Some(target)));
        store.apply_entity_data(1, 9, MetaValue::Bool(false));
        let crystal = store.get(1).unwrap();
        assert_eq!(crystal.beam_target, Some(target));
        assert!(!crystal.shows_bottom);
    }

    #[test]
    fn xp_icons_follow_value_thresholds() {
        let mut store = spawn(EntityKind::ExperienceOrb, DVec3::ZERO, 0);
        for (value, icon) in [
            (0, 0),
            (2, 0),
            (3, 1),
            (16, 2),
            (17, 3),
            (2476, 9),
            (2477, 10),
        ] {
            store.apply_entity_data(1, 8, MetaValue::Int(value));
            assert_eq!(store.get(1).unwrap().xp_icon(), icon, "value {value}");
        }
    }

    /// `ItemFrame.createBoundingBox`: the block centre pushed 0.46875 toward
    /// the wall, 0.75 square and 1/16 deep; a map widens it to a block.
    #[test]
    fn item_frame_sits_against_its_wall() {
        // Facing north (3D id 2): hung on the block to its south.
        let mut store = spawn(EntityKind::ItemFrame, DVec3::new(4.0, 70.0, -3.0), 2);
        let frame = store.get(1).unwrap();
        assert_eq!(*frame.position, DVec3::new(4.5, 70.5, -3.0 + 0.5 + 0.46875));
        let aabb = frame.bounding_box().unwrap();
        assert_eq!(aabb.max - aabb.min, DVec3::new(0.75, 0.75, 0.0625));
        assert_eq!(frame.y_rot, 180.0);

        // Facing up: lying on the block below.
        store.apply_entity_data(1, 8, MetaValue::Direction(1));
        let frame = store.get(1).unwrap();
        assert_eq!(*frame.position, DVec3::new(4.5, 70.5 - 0.46875, -2.5));
        assert_eq!(frame.x_rot, -90.0);
    }

    /// `HangingEntity.setDirection` leaves a painting's pitch alone.
    #[test]
    fn paintings_keep_their_pitch() {
        let mut store = NonLivingStore::new();
        store.spawn(
            1,
            EntityKind::Painting,
            uuid::Uuid::nil(),
            Position::from(DVec3::ZERO),
            DVec3::ZERO,
            0.0,
            30.0,
            3,
        );
        assert_eq!(store.get(1).unwrap().x_rot, 30.0);
    }

    /// `Painting.calculateBoundingBox`: an even side shifts half a block
    /// counter-clockwise (left of the facing) and up.
    #[test]
    fn even_paintings_shift_left_and_up() {
        let mut store = spawn(EntityKind::Painting, DVec3::new(0.0, 64.0, 0.0), 3);
        store.set_painting(
            1,
            Some(PaintingShape {
                width: 2,
                height: 2,
                asset_id: "minecraft:bust".into(),
            }),
        );
        let painting = store.get(1).unwrap();
        // Facing south: counter-clockwise is east.
        assert_eq!(*painting.position, DVec3::new(1.0, 65.0, 0.5 - 0.46875));
        let aabb = painting.bounding_box().unwrap();
        assert_eq!(aabb.max - aabb.min, DVec3::new(2.0, 2.0, 0.0625));
    }

    /// A painting can't face up or down; the update is ignored.
    #[test]
    fn paintings_stay_on_walls() {
        let mut store = spawn(EntityKind::Painting, DVec3::ZERO, 2);
        store.apply_entity_data(1, 8, MetaValue::Direction(0));
        assert_eq!(store.get(1).unwrap().direction, Direction::North);
    }

    /// `AbstractArrow.onSyncedDataUpdated`: landing starts the shake, but not
    /// on the first tick (a spawn already in the ground).
    #[test]
    fn landing_shakes_after_the_first_tick() {
        let mut store = spawn(EntityKind::Arrow, DVec3::ZERO, 0);
        store.apply_entity_data(1, 10, MetaValue::Bool(true));
        assert_eq!(store.get(1).unwrap().shake_time, 0);
        store.entities.get_mut(&1).unwrap().first_tick = false;
        store.apply_entity_data(1, 10, MetaValue::Bool(false));
        store.apply_entity_data(1, 10, MetaValue::Bool(true));
        assert_eq!(store.get(1).unwrap().shake_time, SHAKE_TIME);
        // The server's value quivers it again, unchanged or not.
        store.entities.get_mut(&1).unwrap().shake_time = 0;
        store.apply_entity_data(1, 10, MetaValue::Bool(true));
        assert_eq!(store.get(1).unwrap().shake_time, SHAKE_TIME);
    }

    /// A block appearing around a flying arrow lands it, quivering.
    #[test]
    fn an_arrow_inside_a_block_lands_quivering() {
        let mut e = NonLivingEntity::new(
            EntityKind::Arrow,
            uuid::Uuid::nil(),
            Position::default(),
            DVec3::ZERO,
            0.0,
            0.0,
        );
        e.first_tick = false;
        e.set_in_ground(true);
        assert_eq!(e.shake_time, SHAKE_TIME);
        // Already in the ground, it doesn't quiver again.
        e.shake_time = 0;
        e.set_in_ground(true);
        assert_eq!(e.shake_time, 0);
    }

    /// `LinearInterpolationHandler` eases an orb even before its first tick.
    #[test]
    fn a_new_orb_eases_to_its_first_move() {
        let mut store = spawn(EntityKind::ExperienceOrb, DVec3::ZERO, 1);
        store.teleport(1, Position::from(DVec3::X), None);
        let orb = store.get(1).unwrap();
        assert_eq!(*orb.position, DVec3::ZERO);
        let target = orb.interpolation.unwrap();
        assert_eq!(
            (target.position, target.steps),
            (DVec3::X, INTERPOLATION_STEPS)
        );
    }

    /// A display eases a move over its `teleport_duration`, keeping an
    /// interpolation already heading there, and snaps without one.
    #[test]
    fn a_display_eases_over_its_teleport_duration() {
        let mut store = spawn(EntityKind::BlockDisplay, DVec3::ZERO, 0);
        store.move_delta(1, DVec3::X, false);
        assert_eq!(*store.get(1).unwrap().position, DVec3::X);
        store.apply_entity_data(1, 10, MetaValue::Int(5));
        store.teleport(1, Position::from(DVec3::Y), None);
        let target = |store: &NonLivingStore| {
            let target = store.get(1).unwrap().interpolation.unwrap();
            (target.position, target.steps)
        };
        store
            .entities
            .get_mut(&1)
            .unwrap()
            .interpolation
            .as_mut()
            .unwrap()
            .steps = 2;
        store.teleport(1, Position::from(DVec3::Y), None);
        assert_eq!(target(&store), (DVec3::Y, 2));
        store.teleport(1, Position::from(DVec3::Z), None);
        assert_eq!(target(&store), (DVec3::Z, 5));
    }

    /// With no `teleport_duration` a display snaps a move and its turn,
    /// last tick's included, and drops an ease under way.
    #[test]
    fn a_display_without_a_duration_snaps() {
        let mut store = spawn(EntityKind::TextDisplay, DVec3::ZERO, 0);
        store.entities.get_mut(&1).unwrap().interpolation = Some(Interpolation {
            position: DVec3::Y,
            y_rot: 0.0,
            x_rot: 0.0,
            steps: 2,
        });
        store.teleport(1, Position::from(DVec3::X), None);
        store.rotate(1, 90.0, 10.0, false);
        let display = store.get(1).unwrap();
        assert_eq!(display.interpolation, None);
        assert_eq!(*display.prev_position, DVec3::X);
        assert_eq!((display.prev_y_rot, display.prev_x_rot), (90.0, 10.0));
    }

    /// The bite stays at 0 until the event, then follows the life down, with
    /// the crits thrown on one tick of it.
    #[test]
    fn fangs_bite_once_the_event_starts_them() {
        let chunks = ChunkStore::with_origin_chunk();
        let world = quiet_world(&chunks);
        let start = DVec3::new(0.5, 64.0, 0.5);
        let mut store = spawn(EntityKind::EvokerFangs, start, 0);
        store.tick(&world);
        assert_eq!(store.get(1).unwrap().bite_progress(1.0), 0.0);
        assert!(store.start_fangs_attack(1).is_some());
        for tick in 1..=20 {
            store.tick(&world);
            let progress = store.get(1).unwrap().bite_progress(0.0);
            assert!((progress - tick as f32 / 20.0).abs() < 1e-6, "{tick}");
            let crits = store.take_particles();
            assert_eq!(
                crits.len(),
                if tick == 8 { FANGS_CRITS } else { 0 },
                "{tick}"
            );
            for crit in crits {
                assert_eq!(crit.kind, ServerParticleKind::Crit);
                let from = crit.pos - start;
                assert!(from.x.abs() <= 0.25 && from.z.abs() <= 0.25);
                assert!((1.05..2.05).contains(&from.y));
                assert!(crit.velocity.x.abs() <= 0.3 && crit.velocity.z.abs() <= 0.3);
                assert!((0.3..0.6).contains(&crit.velocity.y));
            }
        }
    }

    #[test]
    fn only_fangs_take_the_bite_event() {
        let mut store = spawn(EntityKind::Snowball, DVec3::ZERO, 0);
        assert!(store.start_fangs_attack(1).is_none());
    }

    /// `WitherSkull.getInertia`; either turns a fifth of the way to its flight.
    #[test]
    fn a_dangerous_wither_skull_flies_slower() {
        let chunks = ChunkStore::with_origin_chunk();
        for (dangerous, inertia) in [(false, 0.95f32), (true, 0.73)] {
            let mut store = flying(EntityKind::WitherSkull, 1);
            store.apply_entity_data(1, 8, MetaValue::Bool(dangerous));
            store.tick(&quiet_world(&chunks));
            let skull = store.get(1).unwrap();
            assert_eq!(skull.velocity.x, 2.1 * f64::from(inertia));
            assert!((skull.y_rot - 18.0).abs() < 1e-3, "{}", skull.y_rot);
        }
    }

    #[test]
    fn an_ominous_item_spawner_holds_its_item_and_pulls_particles_every_fifth_tick() {
        let chunks = ChunkStore::with_origin_chunk();
        let at = DVec3::new(0.5, 64.0, 0.5);
        let mut store = spawn(EntityKind::OminousItemSpawner, at, 0);
        store.set_item(1, 8, Some(ItemStackData::new(ItemKind::Diamond, 1)));
        assert!(store.get(1).unwrap().item.is_some());
        for game_time in 1..=5 {
            let world = TickWorld {
                game_time,
                ..quiet_world(&chunks)
            };
            store.tick(&world);
            let particles = store.take_particles();
            if game_time < 5 {
                assert!(particles.is_empty());
            } else {
                assert!((1..=3).contains(&particles.len()));
                assert!(particles.iter().all(|p| p.pos == at));
            }
        }
        assert_eq!(*store.get(1).unwrap().position, at);
    }

    #[test]
    fn thrown_items_default_to_their_item() {
        let mut store = spawn(EntityKind::Snowball, DVec3::ZERO, 0);
        assert_eq!(
            store.get(1).unwrap().item.as_ref().unwrap().kind,
            ItemKind::Snowball
        );
        // An item frame's item lives at 9, not 8.
        store.spawn(
            2,
            EntityKind::ItemFrame,
            uuid::Uuid::nil(),
            Position::from(DVec3::ZERO),
            DVec3::ZERO,
            0.0,
            0.0,
            2,
        );
        let stack = |kind| Some(ItemStackData::new(kind, 1));
        store.set_item(2, 8, stack(ItemKind::Diamond));
        assert!(store.get(2).unwrap().item.is_none());
        store.set_item(2, 9, stack(ItemKind::Diamond));
        assert_eq!(
            store.get(2).unwrap().item.as_ref().unwrap().kind,
            ItemKind::Diamond
        );
    }

    /// Move deltas build on the server's last position, whatever the client
    /// simulated meanwhile.
    #[test]
    fn moves_decode_against_the_server_position() {
        let mut store = spawn(EntityKind::Snowball, DVec3::new(0.0, 64.0, 0.0), 0);
        store.entities.get_mut(&1).unwrap().position = Position::new(0.0, 64.0, 3.0);
        store.move_delta(1, DVec3::new(0.0, 0.0, 1.5), false);
        assert_eq!(*store.get(1).unwrap().position, DVec3::new(0.0, 64.0, 1.5));
        store.teleport(1, Position::new(5.0, 64.0, 5.0), None);
        store.move_delta(1, DVec3::new(1.0, 0.0, 0.0), false);
        assert_eq!(*store.get(1).unwrap().position, DVec3::new(6.0, 64.0, 5.0));
    }

    /// `ItemFrame.recalculateBoundingBox` moves the decoding base to the
    /// frame's centre, so a move lands from there.
    #[test]
    fn item_frames_decode_moves_from_their_centre() {
        // Facing north on block (4, 70, -3): centred at x 4.5.
        let mut store = spawn(EntityKind::ItemFrame, DVec3::new(4.0, 70.0, -3.0), 2);
        store.move_delta(1, DVec3::new(0.6, 0.0, 0.0), false);
        // 4.5 + 0.6 is in block 5, where the corner's 4.6 isn't.
        assert_eq!(store.get(1).unwrap().position.x, 5.5);
    }

    /// `Projectile.recreateFromPacket` keeps an owner only for a projectile.
    #[test]
    fn only_projectiles_take_an_owner() {
        let mut store = spawn(EntityKind::Trident, DVec3::ZERO, 7);
        assert_eq!(store.get(1).unwrap().owner, None);
        store.set_owner(1, 7);
        assert_eq!(store.get(1).unwrap().owner, Some(7));
        let mut orbs = spawn(EntityKind::ExperienceOrb, DVec3::ZERO, 7);
        orbs.set_owner(1, 7);
        assert_eq!(orbs.get(1).unwrap().owner, None);
    }

    /// An orb lying on the ground stays there: its asked fall collides and
    /// zeroes every tick.
    #[test]
    fn a_resting_orb_stays_put() {
        let chunks = stone_at(8, 64, 8);
        let mut store = spawn(EntityKind::ExperienceOrb, DVec3::new(8.5, 65.0, 8.5), 1);
        store.entities.get_mut(&1).unwrap().first_tick = false;
        let world = quiet_world(&chunks);
        for _ in 0..20 {
            store.tick(&world);
            let orb = store.get(1).unwrap();
            assert_eq!(orb.position.y, 65.0);
            assert_eq!(orb.velocity.y, 0.0);
        }
    }

    /// A jump over 64 blocks snaps instead of easing.
    #[test]
    fn a_far_teleport_snaps() {
        let mut store = spawn(EntityKind::ExperienceOrb, DVec3::ZERO, 1);
        store.teleport(1, Position::new(100.0, 0.0, 0.0), None);
        let orb = store.get(1).unwrap();
        assert_eq!(orb.position.x, 100.0);
        assert_eq!(orb.prev_position.x, 100.0);
        assert_eq!(orb.interpolation, None);
    }

    /// `LinearInterpolationHandler` eases a cart's move and turn together: a
    /// turn keeps the move's target, a move keeps the turn's.
    #[test]
    fn a_cart_eases_its_move_and_turn_together() {
        let mut store = spawn(EntityKind::Minecart, DVec3::ZERO, 0);
        let target = |store: &NonLivingStore| {
            let target = store.get(1).unwrap().interpolation.unwrap();
            (target.position, target.y_rot)
        };
        store.teleport(1, Position::from(DVec3::X), None);
        store.rotate(1, 90.0, 0.0, false);
        assert_eq!(target(&store), (DVec3::X, 90.0));
        store.teleport(1, Position::from(DVec3::Z), None);
        assert_eq!(target(&store), (DVec3::Z, 90.0));
    }

    /// `handleMoveEntity` eases however far the move goes.
    #[test]
    fn a_far_move_packet_still_eases() {
        let mut store = spawn(EntityKind::ExperienceOrb, DVec3::ZERO, 1);
        store.move_delta(1, DVec3::new(100.0, 0.0, 0.0), true);
        let orb = store.get(1).unwrap();
        assert_eq!(orb.position.x, 0.0);
        assert!(orb.interpolation.is_some());
        assert!(orb.on_ground);
    }

    /// The clip asks as the projectile: scaffolding is solid only from above.
    #[test]
    fn projectiles_rise_through_scaffolding() {
        let chunks = ChunkStore::with_origin_chunk();
        let table = BlockStateTable::native();
        let scaffolding =
            table.find_state("scaffolding", &[("bottom", "false"), ("distance", "0")]);
        chunks.set_block_state(8, 65, 8, scaffolding, table);
        let world = quiet_world(&chunks);
        let arrow = |y| {
            NonLivingEntity::new(
                EntityKind::Arrow,
                uuid::Uuid::nil(),
                Position::new(8.5, y, 8.5),
                DVec3::ZERO,
                0.0,
                0.0,
            )
        };
        let clip = |e: &NonLivingEntity, to: DVec3| {
            clip_blocks(&world, *e.position, to, &projectile_context(e))
        };
        // From below, it flies through.
        assert_eq!(clip(&arrow(64.0), DVec3::new(8.5, 67.0, 8.5)), None);
        // From above, it lands on top.
        assert_eq!(
            clip(&arrow(67.0), DVec3::new(8.5, 64.5, 8.5)),
            Some(DVec3::new(8.5, 66.0, 8.5))
        );
    }

    /// `ThrowableProjectile.tick` stops at the first entity on its way.
    #[test]
    fn a_snowball_stops_at_a_pig() {
        let chunks = ChunkStore::with_origin_chunk();
        let targets = [pig_at(2, 2.0)];
        let world = TickWorld {
            targets: &targets,
            ..quiet_world(&chunks)
        };
        let mut store = flying(EntityKind::Snowball, 1);
        store.tick(&world);
        // The pig's box starts at x 1.55.
        assert_eq!(store.get(1).unwrap().position.x, 1.55);
    }

    /// An arrow stops at a mob it can't hurt on the client, and is gone
    /// after hitting a frame's `hurtClient`; a piercing one passes both.
    #[test]
    fn arrows_hit_mobs_and_frames() {
        let chunks = ChunkStore::with_origin_chunk();
        let mob = [pig_at(2, 2.0)];
        let world = TickWorld {
            targets: &mob,
            ..quiet_world(&chunks)
        };
        let mut store = flying(EntityKind::Arrow, 1);
        assert!(store.tick(&world).is_empty());
        assert_eq!(store.get(1).unwrap().position.x, 1.55);

        let frame = [HitTarget {
            takes_arrow: true,
            ..pig_at(3, 2.0)
        }];
        let world = TickWorld {
            targets: &frame,
            ..quiet_world(&chunks)
        };
        let mut store = flying(EntityKind::Arrow, 1);
        assert_eq!(store.tick(&world), vec![1]);

        let mut store = flying(EntityKind::Arrow, 1);
        store.entities.get_mut(&1).unwrap().pierce_level = 1;
        assert!(store.tick(&world).is_empty());
        assert_eq!(store.get(1).unwrap().position.x, 2.5);
    }

    /// `AbstractArrow.onHitBlock` ends piercing and the crit.
    #[test]
    fn landing_ends_piercing() {
        let chunks = stone_at(1, 64, 0);
        let mut store = flying(EntityKind::Arrow, 1);
        let arrow = store.entities.get_mut(&1).unwrap();
        arrow.pierce_level = 2;
        arrow.arrow_flags = FLAG_CRIT;
        store.tick(&quiet_world(&chunks));
        let arrow = store.get(1).unwrap();
        assert!(arrow.in_ground);
        assert_eq!((arrow.pierce_level, arrow.arrow_flags), (0, 0));
    }

    /// `AbstractArrow.canHitEntity`: a teammate of the owning player is
    /// spared; a target past the swept search box isn't looked at.
    #[test]
    fn arrows_spare_teammates_and_look_only_nearby() {
        let chunks = ChunkStore::with_origin_chunk();
        let owner = HitTarget {
            is_player: true,
            ..pig_at(7, -20.0)
        };
        let mate = HitTarget {
            is_player: true,
            takes_arrow: true,
            ..pig_at(2, 2.0)
        };
        let targets = [owner, mate];
        let world = TickWorld {
            targets: &targets,
            teams_allow_damage: &|_, _| false,
            ..quiet_world(&chunks)
        };
        let mut store = flying(EntityKind::Arrow, 1);
        assert!(store.tick(&world).is_empty());
        assert_eq!(store.get(1).unwrap().position.x, 2.5);

        // Outside the box swept by its velocity and grown by 1.
        let far = [pig_at(2, 4.0)];
        let world = TickWorld {
            targets: &far,
            ..quiet_world(&chunks)
        };
        let mut store = flying(EntityKind::Arrow, 1);
        store.entities.get_mut(&1).unwrap().velocity = DVec3::new(0.5, 0.0, 0.0);
        let e = store.get(1).unwrap();
        assert!(hit_candidates(e, 1, &world).next().is_none());
    }

    /// `Projectile.canHitEntity`: the owner is passed until the projectile
    /// has left it.
    #[test]
    fn projectiles_pass_their_owner_until_they_leave_it() {
        let chunks = ChunkStore::with_origin_chunk();
        let owner = [pig_at(7, 2.0)];
        let world = TickWorld {
            targets: &owner,
            ..quiet_world(&chunks)
        };
        let mut store = flying(EntityKind::Snowball, 1);
        store.tick(&world);
        let snowball = store.get(1).unwrap();
        assert_eq!(snowball.position.x, 0.5 + 2.0 * f64::from(0.99f32));
        assert!(!snowball.left_owner);
    }

    /// `Entity.move` stops an orb along the axis it hit.
    #[test]
    fn an_orb_stops_at_a_wall() {
        let chunks = stone_at(9, 64, 8);
        let mut store = spawn(EntityKind::ExperienceOrb, DVec3::new(8.6, 64.0, 8.5), 1);
        let orb = store.entities.get_mut(&1).unwrap();
        orb.first_tick = false;
        orb.velocity = DVec3::new(0.5, 0.0, 0.0);
        let world = quiet_world(&chunks);
        store.tick(&world);
        let orb = store.get(1).unwrap();
        assert_eq!(orb.position.x, 8.75);
        assert_eq!(orb.velocity.x, 0.0);
    }

    #[test]
    fn attached_fireworks_hide() {
        let mut store = spawn(EntityKind::FireworkRocket, DVec3::ZERO, 0);
        store.apply_entity_data(1, 9, MetaValue::OptionalUnsignedInt(Some(5)));
        assert_eq!(store.get(1).unwrap().attached_to, Some(5));
        assert_eq!(store.rockets_attached_to(5), 1);
        store.apply_entity_data(1, 9, MetaValue::OptionalUnsignedInt(None));
        assert_eq!(store.get(1).unwrap().attached_to, None);
        assert_eq!(store.rockets_attached_to(5), 0);
    }

    /// Entities in unloaded chunks don't age or end their first tick.
    #[test]
    fn unloaded_entities_hold_still() {
        let mut store = spawn(EntityKind::Arrow, DVec3::ZERO, 0);
        let chunks = ChunkStore::new(2);
        let world = quiet_world(&chunks);
        store.tick(&world);
        let arrow = store.get(1).unwrap();
        assert_eq!(arrow.tick_count, 0);
        assert!(arrow.first_tick);
    }

    /// A stuck arrow's tick returns before `baseTick`, so it stays on its
    /// first tick, and a later landing doesn't quiver.
    #[test]
    fn a_stuck_arrow_keeps_its_first_tick() {
        let chunks = stone_at(8, 64, 8);
        let mut store = spawn(EntityKind::Arrow, DVec3::new(8.5, 64.5, 8.5), 0);
        let world = quiet_world(&chunks);
        store.tick(&world);
        let arrow = store.get(1).unwrap();
        assert!(arrow.in_ground);
        assert!(arrow.first_tick);
        assert_eq!(arrow.shake_time, 0);
    }

    #[test]
    fn rotation_lerps_a_fifth_along_the_short_arc() {
        assert_eq!(lerp_rotation(0.0, 10.0), 2.0);
        // Unwrapped, as vanilla leaves it: -186 is 174.
        assert_eq!(lerp_rotation(170.0, -170.0), -186.0);
    }
}
