pub mod click;
pub mod default_skin;
pub mod entity_interact;
pub mod interaction;
pub mod inventory;
pub mod item_cooldowns;
pub mod menu_click;
pub mod skin;
pub mod tab_list;

use glam::{dvec2, dvec3};
use inventory::Inventory;

use crate::attribute::{AttributeKind, AttributeMap};
use crate::entity::HURT_DURATION;
use crate::entity::components::{LookDirection, Position, Velocity};
use crate::physics::aabb::Aabb;
use crate::world::block::model::Direction;
use crate::world::block::{BlockStateTable, Fluid, FluidKind};

pub const MAX_AIR_SUPPLY: i32 = 300;
// Vanilla stores player dimensions/eye heights as floats and only widens them
// when combining them with double-precision positions and AABBs.
pub const PLAYER_HALF_WIDTH: f64 = (0.6_f32 / 2.0_f32) as f64;
pub const STANDING_HEIGHT: f64 = 1.8_f32 as f64;
pub const CROUCH_HEIGHT: f64 = 1.5_f32 as f64;
pub const SWIMMING_HEIGHT: f64 = 0.6_f32 as f64;
pub const STANDING_EYE_HEIGHT: f32 = 1.62;
pub const CROUCH_EYE_HEIGHT: f32 = 1.27;
pub const SWIMMING_EYE_HEIGHT: f32 = 0.4;
const SLEEPING_EYE_HEIGHT: f32 = 0.2;
// Entity.checkInsideBlocks passes the float literal through AABB's double API.
const INSIDE_BLOCK_MARGIN: f64 = 1.0e-5_f32 as f64;

// TODO: migrate the remaining raw `game_mode == N` checks to shared constants
// or an enum.
/// Matches vanilla GameType.isSurvival(): Survival (0) or Adventure (2).
pub fn is_survival(game_mode: u8) -> bool {
    game_mode == 0 || game_mode == 2
}

/// `GameType.CREATIVE`'s id.
pub const CREATIVE: u8 = 1;
/// `GameType.SPECTATOR`'s id, the last.
pub const SPECTATOR: u8 = 3;

/// Matches vanilla GameType.isCreative(): Creative (1).
pub fn is_creative(game_mode: u8) -> bool {
    game_mode == CREATIVE
}

/// `StringUtil.isValidPlayerName`, which `ExtraCodecs.PLAYER_NAME` enforces
/// before a profile can be looked up by name.
pub fn valid_player_name(name: &str) -> bool {
    name.chars().count() <= 16 && name.chars().all(|c| ('!'..='~').contains(&c))
}

/// Spectator (3).
/// `Permissions.COMMANDS_GAMEMASTER`'s level.
const GAMEMASTER_PERMISSION_LEVEL: u8 = 2;

pub fn is_spectator(game_mode: u8) -> bool {
    game_mode == SPECTATOR
}

pub(crate) fn is_water_block(
    state: pomme_block::BlockState,
    block_state_table: BlockStateTable,
) -> bool {
    block_state_table.block_state_data(state).fluid().kind == FluidKind::Water
}

/// Vanilla `EntityFluidInteraction.update`'s eye test for water: `eye` is in
/// its block's water, below `FluidState.getHeightForCamera`, which a source
/// under a sturdy face fills.
// TODO: the local player's `eyes_in_water` still reads `getHeight`.
pub(crate) fn eye_in_water(
    chunks: &crate::world::chunk::ChunkStore,
    block_state_table: BlockStateTable,
    eye: glam::DVec3,
) -> bool {
    let block = eye.floor().as_ivec3();
    let fluid = block_state_table
        .block_state_data(chunks.get_block_state(block.x, block.y, block.z))
        .fluid();
    if fluid.kind != FluidKind::Water {
        return false;
    }
    let above =
        block_state_table.block_state_data(chunks.get_block_state(block.x, block.y + 1, block.z));
    let source = fluid.amount == 8 && !fluid.falling;
    let height = if source && above.is_full_face_sturdy(Direction::Down) == Some(true) {
        1.0
    } else {
        water_height(chunks, block_state_table, block.x, block.y, block.z, fluid)
    };
    eye.y <= f64::from(block.y) + height
}

/// Vanilla `FluidState.getHeight` for water: `amount / 9` of a block (in
/// float math), or the whole block under more water.
fn water_height(
    chunks: &crate::world::chunk::ChunkStore,
    block_state_table: BlockStateTable,
    x: i32,
    y: i32,
    z: i32,
    fluid: Fluid,
) -> f64 {
    if is_water_block(chunks.get_block_state(x, y + 1, z), block_state_table) {
        1.0
    } else {
        f64::from(fluid.height())
    }
}

/// Vanilla `EntityFluidInteraction.update` for water over `bounds`, a
/// bounding box (scanned deflated by 0.001): how high the water reaches above
/// its bottom, and the current it gathered.
pub(crate) fn water_contact(
    chunks: &crate::world::chunk::ChunkStore,
    block_state_table: BlockStateTable,
    bounds: &crate::physics::aabb::Aabb,
) -> WaterContact {
    const MARGIN: f64 = 0.001;
    let feet_y = bounds.min.y;
    let x0 = (bounds.min.x + MARGIN).floor() as i32;
    let x1 = (bounds.max.x - MARGIN).ceil() as i32 - 1;
    let y0 = (bounds.min.y + MARGIN).floor() as i32;
    let y1 = (bounds.max.y - MARGIN).ceil() as i32 - 1;
    let z0 = (bounds.min.z + MARGIN).floor() as i32;
    let z1 = (bounds.max.z - MARGIN).ceil() as i32 - 1;

    let mut contact = WaterContact::default();
    for bx in x0..=x1 {
        for by in y0..=y1 {
            for bz in z0..=z1 {
                let f = block_state_table
                    .block_state_data(chunks.get_block_state(bx, by, bz))
                    .fluid();
                if f.kind != FluidKind::Water {
                    continue;
                }
                let fluid_top =
                    f64::from(by) + water_height(chunks, block_state_table, bx, by, bz, f);
                if fluid_top < feet_y + MARGIN {
                    continue;
                }

                contact.height = contact.height.max(fluid_top - feet_y);
                let mut flow = water_flow_at(chunks, block_state_table, bx, by, bz, f);
                // Shallow contact scales the flow by the height so far.
                if contact.height < 0.4 {
                    flow *= contact.height;
                }
                contact.current += flow;
                contact.count += 1;
            }
        }
    }
    contact
}

/// [`water_contact`]'s result.
#[derive(Default)]
pub(crate) struct WaterContact {
    pub height: f64,
    current: glam::DVec3,
    count: u32,
}

impl WaterContact {
    /// `CurrentAccumulator.applyTo` at water's 0.014: players average the
    /// currents (`average`), other entities normalize them.
    pub(crate) fn current_impulse(&self, velocity: glam::DVec3, average: bool) -> glam::DVec3 {
        if self.count == 0 || self.current.length_squared() < f64::from(1.0e-5_f32) {
            return glam::DVec3::ZERO;
        }
        let mut impulse = if average {
            self.current * (1.0 / f64::from(self.count))
        } else {
            crate::util::java_normalize(self.current)
        };
        impulse *= 0.014;
        if velocity.x.abs() < 0.003
            && velocity.z.abs() < 0.003
            && impulse.length() < 0.004_500_000_000_000_000_5
        {
            impulse = crate::util::java_normalize(impulse) * 0.004_500_000_000_000_000_5;
        }
        impulse
    }
}

/// `Direction.Plane.HORIZONTAL` order.
const HORIZONTAL: [Direction; 4] = [
    Direction::North,
    Direction::East,
    Direction::South,
    Direction::West,
];

#[inline]
fn affects_water_flow(f: Fluid) -> bool {
    matches!(f.kind, FluidKind::Empty | FluidKind::Water)
}

fn water_flow_at(
    chunks: &crate::world::chunk::ChunkStore,
    block_state_table: BlockStateTable,
    x: i32,
    y: i32,
    z: i32,
    state_fluid: Fluid,
) -> glam::DVec3 {
    debug_assert_eq!(state_fluid.kind, FluidKind::Water);
    let own_height = state_fluid.height();
    let mut flow_x = 0.0_f64;
    let mut flow_z = 0.0_f64;

    for direction in HORIZONTAL {
        let [dx, _, dz] = direction.offset();
        let nx = x + dx;
        let nz = z + dz;
        let neighbor_state = chunks.get_block_state(nx, y, nz);
        let neighbor_block_state_data = block_state_table.block_state_data(neighbor_state);
        let neighbor_fluid = neighbor_block_state_data.fluid();
        if !affects_water_flow(neighbor_fluid) {
            continue;
        }

        let mut neighbor_height = neighbor_fluid.height();
        let mut distance = 0.0_f32;
        if neighbor_height == 0.0 {
            let below_fluid = block_state_table
                .block_state_data(chunks.get_block_state(nx, y - 1, nz))
                .fluid();
            if !neighbor_block_state_data.blocks_motion() && affects_water_flow(below_fluid) && {
                neighbor_height = below_fluid.height();
                neighbor_height > 0.0
            } {
                distance = own_height - (neighbor_height - 0.888_888_9_f32);
            }
        } else if neighbor_height > 0.0 {
            distance = own_height - neighbor_height;
        }
        if distance != 0.0 {
            flow_x += f64::from((dx as f32) * distance);
            flow_z += f64::from((dz as f32) * distance);
        }
    }

    let mut flow = dvec3(flow_x, 0.0, flow_z);
    if state_fluid.falling {
        for direction in HORIZONTAL {
            let [dx, _, dz] = direction.offset();
            let nx = x + dx;
            let nz = z + dz;
            let solid_face = |by| {
                let state = chunks.get_block_state(nx, by, nz);
                let block_state_data = block_state_table.block_state_data(state);
                let same_water = block_state_data.fluid().kind == FluidKind::Water;
                !same_water
                    && !matches!(block_state_data.id(), "ice" | "frosted_ice")
                    && block_state_data.is_full_face_sturdy(direction) == Some(true)
            };
            if solid_face(y) || solid_face(y + 1) {
                flow = crate::util::java_normalize(flow) + dvec3(0.0, -6.0, 0.0);
                break;
            }
        }
    }
    crate::util::java_normalize(flow)
}

/// Vanilla `PlayerModelPart`, in mask-bit order.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize, serde::Serialize,
)]
#[serde(rename_all = "snake_case")]
pub enum PlayerModelPart {
    Cape,
    Jacket,
    LeftSleeve,
    RightSleeve,
    LeftPantsLeg,
    RightPantsLeg,
    Hat,
}

impl PlayerModelPart {
    pub fn mask(self) -> u8 {
        1 << self as u8
    }

    /// Whether the mask `parts` shows this part.
    pub fn shown_in(self, parts: u8) -> bool {
        parts & self.mask() != 0
    }
}

pub struct LocalPlayer {
    pub position: Position,
    pub prev_position: Position,
    pub velocity: Velocity,
    pub look_dir: LookDirection,
    pub prev_look_dir: LookDirection,
    pub body_y_rot: f32,
    pub prev_body_y_rot: f32,
    pub on_ground: bool,
    /// Vanilla `Entity.fallDistance`.
    pub fall_distance: f64,
    pub health: f32,
    pub death_time: u32,
    pub absorption: f32,
    pub max_health: f32,
    /// `camera_distance` attribute (`UpdateAttributes`); how far the
    /// third-person camera backs off before wall collision.
    pub camera_distance: f32,
    pub attributes: AttributeMap,
    pub hurt_time: u8,
    pub hurt_dir: f32,
    flash_on_set_health: bool,
    pub food: u32,
    pub armor: u32,
    pub saturation: f32,
    pub inventory: Inventory,
    pub sprinting: bool,
    /// The physical CROUCHING pose, chosen by `Player.updatePlayerPose`.
    pub crouching: bool,
    /// `LocalPlayer`'s private `crouching` movement flag.
    pub movement_crouching: bool,
    // TODO: remaining Abilities fields - invulnerable, instabuild, may_build
    pub flying: bool,
    pub may_fly: bool,
    pub fly_speed: f32,
    pub walk_speed: f32,
    pub jump_trigger_time: u32,
    pub no_jump_delay: u32,
    pub was_jump_pressed: bool,
    /// Vanilla `autoJumpEnabled`: the Auto-Jump option as of the last
    /// position sent, and on until the first.
    pub auto_jump_enabled: bool,
    /// Vanilla `autoJumpTime`: ticks left of the jump an obstacle started.
    pub auto_jump_time: u32,
    /// The last tick jumped for `auto_jump_time` (`ClientInput.makeJump`).
    pub auto_jumping: bool,
    /// The Sprint Window option, read as a double tap starts.
    pub sprint_window: u32,
    /// Vanilla `jumpRidingTicks`: ride-jump charge ticks; negative counts up
    /// through the post-jump refractory window.
    pub jump_riding_ticks: i32,
    /// Vanilla `jumpRidingScale`: jump-bar fill, 0..=1.
    pub jump_riding_scale: f32,
    /// Vanilla `onUpdateAbilities`: a locally toggled `flying` still has to be
    /// reported to the server via `ServerboundPlayerAbilities`.
    pub abilities_dirty: bool,
    pub eye_height: f32,
    pub prev_eye_height: f32,
    pub walk_dist: f32,
    pub prev_walk_dist: f32,
    pub bob: f32,
    pub prev_bob: f32,
    pub horizontal_collision: bool,
    /// Vanilla `Entity.minorHorizontalCollision`.
    pub minor_horizontal_collision: bool,
    /// Vanilla `Entity.mainSupportingBlockPos`.
    pub main_supporting_block_pos: Option<crate::position::BlockPos>,
    /// Vanilla `Entity.onGroundNoBlocks`.
    pub on_ground_no_blocks: bool,
    /// Vanilla `Entity.pistonDeltas`: this game tick's piston movement per
    /// axis, capped at 0.51.
    pub piston_deltas: [f64; 3],
    pub piston_deltas_tick: u64,
    /// Vanilla `zza`/`xxa`: the move input the last `aiStep` travelled with.
    pub move_forward: f32,
    pub move_strafe: f32,
    pub sprint_toggle_timer: u32,
    /// Last tick's input, as `LocalPlayer.aiStep` samples it.
    pub was_forward_pressed: bool,
    pub was_shift_pressed: bool,
    pub in_water: bool,
    /// Vanilla `getFluidHeight(WATER)`: water surface height above the feet.
    pub fluid_height: f64,
    pub eyes_in_water: bool,
    /// Vanilla `LocalPlayer.wasUnderwater`, a tick behind eye contact.
    pub under_water: bool,
    /// The shared swimming flag.
    pub swimming: bool,
    /// The shared glowing flag.
    pub glowing: bool,
    /// The shared fire flag.
    pub on_fire: bool,
    /// The shared invisible flag.
    pub invisible: bool,
    /// The physical SWIMMING pose, chosen by `Player.updatePlayerPose`.
    pub swimming_pose: bool,
    /// The shared fall-flying flag: gliding on an elytra.
    pub fall_flying: bool,
    /// `LivingEntity.fallFlyTicks`.
    pub fall_fly_ticks: u32,
    pub elytra: crate::entity::elytra::ElytraAnimationState,
    /// `ClientAvatarState.deltaMovementOnPreviousTick`.
    pub prev_velocity: Velocity,
    /// The physical FALL_FLYING pose, chosen by `Player.updatePlayerPose`.
    pub fall_flying_pose: bool,
    /// `LocalPlayer.aiStep` started gliding this tick, so its
    /// `START_FALL_FLYING` command is still to go out.
    pub start_fall_flying: bool,
    /// `LocalPlayer.wasFallFlying`, as of the last tick's start check.
    pub was_fall_flying: bool,
    /// A glide began since the last tick, so its elytra wind is still to start.
    pub start_elytra_wind: bool,
    /// `Entity.DATA_AIR_SUPPLY_ID`, as the server last sent it.
    pub air_supply: i32,
    /// `Avatar.DATA_PLAYER_MODE_CUSTOMISATION`, as the server last sent it:
    /// the `PlayerModelPart` mask the model and hand draw.
    pub skin_parts: u8,
    /// Vanilla LocalPlayer.portalEffectIntensity: drives the full-screen
    /// portal overlay while standing in a nether portal.
    pub portal_effect_intensity: f32,
    pub prev_portal_effect_intensity: f32,
    /// Vanilla LivingEntity SLEEPING_POS metadata: Some while in a bed.
    pub sleeping_pos: Option<crate::position::BlockPos>,
    /// Vanilla Player.sleepCounter: drives the sleep overlay fade.
    pub sleep_counter: u32,
    pub game_mode: u8,
    /// Vanilla `permissions()` as its level, 0 to 4, which the server sends
    /// to each new `LocalPlayer`.
    pub permission_level: u8,
    pub score: i32,
    pub entity_id: i32,
    pub experience_level: i32,
    pub experience_progress: f32,
    pub effects: crate::mob_effect::ActiveMobEffects,
    /// Vanilla `LocalPlayer.dropSpamThrottler`, gating creative drops.
    pub drop_spam: DropThrottle,
    pub movement_sounds: crate::physics::movement_sound::MovementSounds,
}

/// Vanilla `TickThrottler(20, 1280)`: each drop adds 20, each tick takes one
/// back, and drops stop while 1280 or more are owed.
#[derive(Default)]
pub struct DropThrottle {
    count: u32,
}

impl DropThrottle {
    pub fn tick(&mut self) {
        self.count = self.count.saturating_sub(1);
    }

    pub fn increment(&mut self) {
        self.count += 20;
    }

    /// Vanilla `LocalPlayer.canDropItems`.
    pub fn can_drop(&self) -> bool {
        self.count < 1280
    }
}

impl LocalPlayer {
    /// Vanilla `LivingEntity.setSprinting`: the flag, and the sprint speed
    /// modifier taken off and put back on with it. A server's attribute
    /// update replaces the modifiers, so the two can disagree until the next
    /// call, as in vanilla.
    pub fn set_sprinting(&mut self, sprinting: bool) {
        // `SPEED_MODIFIER_SPRINTING`: 0.3f, widened into the attribute's double.
        const AMOUNT: f64 = 0.3_f32 as f64;
        self.sprinting = sprinting;
        self.attributes.set_modifier(
            AttributeKind::MovementSpeed,
            "minecraft:sprinting",
            sprinting.then_some(AMOUNT),
        );
    }

    /// An attribute's value; the player's supplier has every one read here.
    /// `Player.canUseGameMasterBlocks`.
    pub fn can_use_game_master_blocks(&self) -> bool {
        is_creative(self.game_mode) && self.permission_level >= GAMEMASTER_PERMISSION_LEVEL
    }

    pub fn attribute(&self, attribute: AttributeKind) -> f64 {
        self.attributes
            .value(attribute)
            .expect("the player's supplier has the attribute")
    }

    pub fn new() -> Self {
        Self {
            position: Position::default(),
            prev_position: Position::default(),
            velocity: Velocity::default(),
            look_dir: LookDirection::default(),
            prev_look_dir: LookDirection::default(),
            body_y_rot: 0.0,
            prev_body_y_rot: 0.0,
            on_ground: false,
            fall_distance: 0.0,
            health: 20.0,
            death_time: 0,
            absorption: 0.0,
            max_health: 20.0,
            camera_distance: crate::renderer::camera::THIRD_PERSON_DISTANCE,
            attributes: AttributeMap::player(),
            hurt_time: 0,
            hurt_dir: 0.0,
            flash_on_set_health: false,
            food: 20,
            armor: 0,
            saturation: 5.0,
            inventory: Inventory::new(),
            sprinting: false,
            crouching: false,
            movement_crouching: false,
            flying: false,
            may_fly: false,
            fly_speed: 0.05,
            walk_speed: 0.1,
            jump_trigger_time: 0,
            no_jump_delay: 0,
            was_jump_pressed: false,
            auto_jump_enabled: true,
            auto_jump_time: 0,
            auto_jumping: false,
            sprint_window: u32::from(crate::app::input::ControlOptions::default().sprint_window),
            jump_riding_ticks: 0,
            jump_riding_scale: 0.0,
            abilities_dirty: false,
            eye_height: STANDING_EYE_HEIGHT,
            prev_eye_height: STANDING_EYE_HEIGHT,
            walk_dist: 0.0,
            prev_walk_dist: 0.0,
            bob: 0.0,
            prev_bob: 0.0,
            horizontal_collision: false,
            minor_horizontal_collision: false,
            main_supporting_block_pos: None,
            on_ground_no_blocks: false,
            piston_deltas: [0.0; 3],
            piston_deltas_tick: 0,
            move_forward: 0.0,
            move_strafe: 0.0,
            sprint_toggle_timer: 0,
            was_forward_pressed: false,
            was_shift_pressed: false,
            in_water: false,
            fluid_height: 0.0,
            eyes_in_water: false,
            under_water: false,
            swimming: false,
            glowing: false,
            on_fire: false,
            invisible: false,
            swimming_pose: false,
            fall_flying: false,
            fall_fly_ticks: 0,
            elytra: Default::default(),
            prev_velocity: Velocity::new(0.0, 0.0, 0.0),
            fall_flying_pose: false,
            start_fall_flying: false,
            was_fall_flying: false,
            start_elytra_wind: false,
            air_supply: MAX_AIR_SUPPLY,
            skin_parts: 0,
            portal_effect_intensity: 0.0,
            prev_portal_effect_intensity: 0.0,
            sleeping_pos: None,
            sleep_counter: 0,
            game_mode: 0,
            permission_level: 0,
            score: 0,
            entity_id: -1,
            experience_level: 0,
            experience_progress: 0.0,
            effects: crate::mob_effect::ActiveMobEffects::default(),
            drop_spam: DropThrottle::default(),
            movement_sounds: Default::default(),
        }
    }

    pub fn reset_death_time(&mut self) {
        self.death_time = 0;
    }

    /// ClientboundRespawn always constructs a fresh LocalPlayer. Keep bit 2
    /// then restores only synced entity data plus velocity/rotation; ordinary
    /// player state such as inventory, food and XP comes from fresh defaults
    /// until the server synchronizes it again.
    pub fn reset_for_respawn(&mut self, keep_entity_data: bool) {
        let kept_health = self.health;
        let kept_absorption = self.absorption;
        let kept_score = self.score;
        let kept_velocity = self.velocity;
        let kept_look = self.look_dir;
        let kept_sprinting = self.sprinting;
        let kept_swimming = self.swimming;
        let kept_crouching = self.crouching;
        let kept_swimming_pose = self.swimming_pose;
        let kept_fall_flying = self.fall_flying;
        let kept_fall_flying_pose = self.fall_flying_pose;
        let kept_air_supply = self.air_supply;
        let kept_skin_parts = self.skin_parts;
        let kept_sleeping_pos = self.sleeping_pos;

        self.death_time = 0;
        self.reset_hurt_state();
        self.effects = crate::mob_effect::ActiveMobEffects::default();
        self.inventory = Inventory::new();
        self.food = 20;
        self.armor = 0;
        self.saturation = 5.0;
        self.experience_level = 0;
        self.experience_progress = 0.0;
        self.flying = false;
        self.may_fly = false;
        self.fly_speed = 0.05;
        self.walk_speed = 0.1;
        self.jump_trigger_time = 0;
        self.no_jump_delay = 0;
        self.was_jump_pressed = false;
        self.auto_jump_enabled = true;
        self.auto_jump_time = 0;
        self.auto_jumping = false;
        self.permission_level = 0;
        self.jump_riding_ticks = 0;
        self.jump_riding_scale = 0.0;
        // Vanilla's new `LocalPlayer` starts with `yBodyRot` 0.
        self.body_y_rot = 0.0;
        self.prev_body_y_rot = 0.0;
        self.abilities_dirty = false;
        self.eye_height = STANDING_EYE_HEIGHT;
        self.prev_eye_height = STANDING_EYE_HEIGHT;
        self.walk_dist = 0.0;
        self.prev_walk_dist = 0.0;
        self.bob = 0.0;
        self.prev_bob = 0.0;
        self.movement_sounds = Default::default();
        self.horizontal_collision = false;
        self.minor_horizontal_collision = false;
        self.main_supporting_block_pos = None;
        self.on_ground_no_blocks = false;
        self.fall_distance = 0.0;
        self.sprint_toggle_timer = 0;
        self.was_forward_pressed = false;
        self.was_shift_pressed = false;
        self.movement_crouching = false;
        self.in_water = false;
        self.fluid_height = 0.0;
        self.eyes_in_water = false;
        self.under_water = false;
        self.swimming = false;
        self.swimming_pose = false;
        self.fall_flying = false;
        self.fall_fly_ticks = 0;
        self.elytra = Default::default();
        self.fall_flying_pose = false;
        self.start_fall_flying = false;
        self.was_fall_flying = false;
        self.start_elytra_wind = false;
        self.sleep_counter = 0;
        self.on_ground = false;

        if keep_entity_data {
            // SynchedEntityData copied by vanilla includes these Pomme-modeled
            // values; movement and rotation are copied explicitly as well.
            self.health = kept_health;
            self.absorption = kept_absorption;
            self.score = kept_score;
            self.velocity = kept_velocity;
            self.look_dir = kept_look;
            self.prev_look_dir = kept_look;
            self.sprinting = kept_sprinting;
            self.swimming = kept_swimming;
            self.crouching = kept_crouching;
            self.swimming_pose = kept_swimming_pose;
            self.fall_flying = kept_fall_flying;
            self.fall_flying_pose = kept_fall_flying_pose;
            self.air_supply = kept_air_supply;
            self.skin_parts = kept_skin_parts;
            self.sleeping_pos = kept_sleeping_pos;
        } else {
            self.health = 20.0;
            self.absorption = 0.0;
            self.score = 0;
            self.velocity = Velocity::default();
            self.look_dir = LookDirection::new(-180.0, 0.0);
            self.prev_look_dir = self.look_dir;
            self.sprinting = false;
            self.crouching = false;
            self.air_supply = MAX_AIR_SUPPLY;
            self.skin_parts = 0;
            self.sleeping_pos = None;
        }
    }

    /// The shared entity flags (bit 0 on fire, bit 3 sprinting, bit 4
    /// swimming, bit 5 invisible, bit 6 glowing, bit 7 fall flying) the server
    /// sets on the local player.
    // TODO: vanilla's sprint speed modifier only follows a local
    // `setSprinting`; this server flag also drives pomme's movement speed.
    pub fn sync_shared_flags(&mut self, flags: u8) {
        self.on_fire = crate::entity::shared_flags_on_fire(flags);
        self.sprinting = flags & 0x08 != 0;
        self.swimming = flags & 0x10 != 0;
        self.glowing = crate::entity::shared_flags_glowing(flags);
        self.invisible = crate::entity::shared_flags_invisible(flags);
        self.set_fall_flying(flags & 0x80 != 0);
    }

    /// The shared fall-flying flag set, and `LocalPlayer.onSyncedDataUpdated`:
    /// gliding when it wasn't last tick starts the elytra wind.
    pub fn set_fall_flying(&mut self, fall_flying: bool) {
        self.fall_flying = fall_flying;
        if fall_flying && !self.was_fall_flying {
            self.start_elytra_wind = true;
        }
    }

    pub fn snapshot_render_state(&mut self) {
        self.prev_position = self.position;
        self.prev_look_dir = self.look_dir;
        self.prev_eye_height = self.eye_height;
        self.prev_body_y_rot = self.body_y_rot;
    }

    pub fn tick_death(&mut self) {
        self.death_time = (self.death_time + 1).min(20);
    }

    pub fn death_animation_finished(&self) -> bool {
        self.death_time >= 20
    }

    pub fn apply_server_health(&mut self, health: f32) {
        if self.flash_on_set_health && health < self.health {
            self.mark_hurt();
        }
        self.health = health;
        self.flash_on_set_health = true;
    }

    pub fn mark_hurt(&mut self) {
        self.hurt_time = HURT_DURATION;
    }

    pub fn animate_hurt(&mut self, yaw: f32) {
        self.mark_hurt();
        self.hurt_dir = yaw;
    }

    pub fn tick_hurt(&mut self) {
        if self.hurt_time > 0 {
            self.hurt_time -= 1;
        }
    }

    /// Login and respawn build a fresh vanilla `LocalPlayer`, so hurt state
    /// does not survive a life.
    pub fn reset_hurt_state(&mut self) {
        self.hurt_time = 0;
        self.hurt_dir = 0.0;
        self.flash_on_set_health = false;
    }

    /// `Player.isAffectedByFluids`.
    pub fn is_affected_by_fluids(&self) -> bool {
        !self.flying
    }

    /// `FireworkRocketEntity.tick`'s push on the glider it's attached to.
    pub fn firework_boost(&mut self) {
        if !self.fall_flying {
            return;
        }
        let look = crate::physics::movement::view_vector(
            self.look_dir.x_rot_deg(),
            self.look_dir.y_rot_deg(),
        );
        let movement = *self.velocity;
        *self.velocity = movement + (look * 0.1 + (look * 1.5 - movement) * 0.5);
    }

    /// `Player.canGlide`: off the ground, not riding, levitating or flying,
    /// and wearing a glider in the slot it equips to
    /// (`LivingEntity.canGlideUsing`) that the next damage won't break.
    pub fn can_glide(&self, is_passenger: bool, selected: u8) -> bool {
        use pomme_item::components::{EquipmentSlot, Equippable};
        use pomme_registry::builtin::DataComponentKind;
        if self.flying || self.on_ground || is_passenger || self.effects.has("levitation") {
            return false;
        }
        EquipmentSlot::ALL.iter().any(|&slot| {
            self.inventory
                .equipped(slot, selected)
                .is_some_and(|stack| {
                    stack.has_component(DataComponentKind::Glider)
                        && stack
                            .component::<Equippable>()
                            .is_some_and(|equippable| equippable.slot == slot)
                        && !stack.next_damage_will_break()
                })
        })
    }

    /// FALL_FLYING is sized as SWIMMING is.
    fn swimming_sized_pose(&self) -> bool {
        self.swimming_pose || self.fall_flying_pose
    }

    /// `LivingEntity.isVisuallySwimming`: the SWIMMING pose, or FALL_FLYING
    /// held after gliding stops.
    pub fn is_visually_swimming(&self) -> bool {
        self.swimming_pose || (!self.fall_flying && self.fall_flying_pose)
    }

    pub fn height(&self) -> f64 {
        if self.swimming_sized_pose() {
            SWIMMING_HEIGHT
        } else if self.crouching {
            CROUCH_HEIGHT
        } else {
            STANDING_HEIGHT
        }
    }

    pub fn bounding_box(&self) -> Aabb {
        Aabb::from_center(self.position.into(), PLAYER_HALF_WIDTH, self.height() / 2.0)
    }

    pub fn target_eye_height(&self) -> f32 {
        if self.is_sleeping() {
            SLEEPING_EYE_HEIGHT
        } else if self.swimming_sized_pose() {
            SWIMMING_EYE_HEIGHT
        } else if self.crouching {
            CROUCH_EYE_HEIGHT
        } else {
            STANDING_EYE_HEIGHT
        }
    }

    pub fn tick_eye_height(&mut self) {
        self.prev_eye_height = self.eye_height;
        self.eye_height += (self.target_eye_height() - self.eye_height) * 0.5;
    }

    /// [`crate::entity::turn_body`] for this tick's move of (`dx`, `dz`).
    pub fn tick_body_rotation(&mut self, dx: f64, dz: f64, swinging: bool) {
        self.body_y_rot =
            crate::entity::turn_body(self.body_y_rot, self.look_dir.y_rot_deg(), dx, dz, swinging);
    }

    /// Accumulates walk distance and a smoothed bob amplitude for view bobbing,
    /// mirroring vanilla `AbstractClientPlayer.updateBob`.
    pub fn tick_bob(&mut self, dx: f64, dz: f64, dead: bool) {
        self.prev_walk_dist = self.walk_dist;
        // Vanilla LocalPlayer.move: addWalkedDistance(len * 0.6).
        self.walk_dist += dvec2(dx, dz).length() as f32 * 0.6;
        // updateBob's target is horizontal speed, not the walk delta.
        let target = if !dead && self.on_ground && !self.swimming {
            (dvec2(self.velocity.x, self.velocity.z).length() as f32).min(0.1)
        } else {
            0.0
        };
        self.prev_bob = self.bob;
        self.bob += (target - self.bob) * 0.4;
    }

    pub fn prev_eye_pos(&self) -> Position {
        self.prev_position + dvec3(0.0, f64::from(self.prev_eye_height), 0.0)
    }

    pub fn eye_pos(&self) -> Position {
        self.position + dvec3(0.0, f64::from(self.eye_height), 0.0)
    }

    pub fn update_water_state(
        &mut self,
        chunks: &crate::world::chunk::ChunkStore,
        block_state_table: BlockStateTable,
        is_passenger: bool,
    ) {
        self.refresh_water_interaction(chunks, block_state_table);
        self.update_swimming_state(chunks, block_state_table, is_passenger);
    }

    /// Vanilla `Entity.updateFluidInteraction`, which
    /// `LivingEntity.checkFallDamage` repeats mid-move.
    pub(crate) fn refresh_water_interaction(
        &mut self,
        chunks: &crate::world::chunk::ChunkStore,
        block_state_table: BlockStateTable,
    ) {
        let half_w = PLAYER_HALF_WIDTH;
        let height = self.height();
        let eye_height = f64::from(self.target_eye_height());
        let velocity_before_current = *self.velocity;
        let feet_y = self.position.y;
        let bounds = crate::physics::aabb::Aabb::new(
            glam::dvec3(self.position.x - half_w, feet_y, self.position.z - half_w),
            glam::dvec3(
                self.position.x + half_w,
                feet_y + height,
                self.position.z + half_w,
            ),
        );
        let water = water_contact(chunks, block_state_table, &bounds);
        if !self.flying {
            let impulse = water.current_impulse(*self.velocity, true);
            *self.velocity += impulse;
        }
        let fluid_height = water.height;

        let eye_y = self.position.y + eye_height;
        let eye_block_x = self.position.x.floor() as i32;
        let eye_block_y = eye_y.floor() as i32;
        let eye_block_z = self.position.z.floor() as i32;
        let eye_fluid = block_state_table
            .block_state_data(chunks.get_block_state(eye_block_x, eye_block_y, eye_block_z))
            .fluid();
        let eye_fluid_top = if eye_fluid.kind == FluidKind::Water {
            let above = chunks.get_block_state(eye_block_x, eye_block_y + 1, eye_block_z);
            f64::from(eye_block_y)
                + if is_water_block(above, block_state_table) {
                    1.0
                } else {
                    f64::from(eye_fluid.height())
                }
        } else {
            f64::NEG_INFINITY
        };

        self.fluid_height = fluid_height;
        // Vanilla `wasTouchingWater` is exactly "fluid height > 0".
        let was_in_water = self.in_water;
        self.in_water = fluid_height > 0.0;
        // `Player.doWaterSplashEffect` skips spectators.
        if self.in_water
            && !was_in_water
            && !self.movement_sounds.first_tick
            && !is_spectator(self.game_mode)
        {
            crate::physics::movement_sound::splash(
                &mut self.movement_sounds,
                velocity_before_current,
            );
        }
        if self.in_water {
            // `Entity.updateFluidInteraction` resets fall distance.
            self.fall_distance = 0.0;
        }
        // Eyes count only below the fluid surface.
        self.eyes_in_water = eye_fluid.kind == FluidKind::Water && eye_y <= eye_fluid_top;
    }

    fn update_swimming_state(
        &mut self,
        chunks: &crate::world::chunk::ChunkStore,
        block_state_table: BlockStateTable,
        is_passenger: bool,
    ) {
        // `Entity.updateSwimming`: starts with eyes and feet in water, latches
        // until sprint or water ends, and clears while riding.
        self.swimming = if self.flying || is_passenger {
            false
        } else if self.swimming {
            self.sprinting && self.in_water
        } else {
            let feet_state = chunks.get_block_state(
                self.position.x.floor() as i32,
                self.position.y.floor() as i32,
                self.position.z.floor() as i32,
            );
            self.sprinting
                && self.under_water
                && self.in_water
                && is_water_block(feet_state, block_state_table)
        };
    }

    /// Vanilla Entity.checkInsideBlocks: a nether portal counts as entered when
    /// the bounding box deflated by the widened float `1.0E-5f` overlaps its
    /// (full) block cell.
    pub fn is_inside_nether_portal(
        &self,
        chunks: &crate::world::chunk::ChunkStore,
        block_state_table: BlockStateTable,
    ) -> bool {
        let half_w = PLAYER_HALF_WIDTH;
        let x0 = (self.position.x - half_w + INSIDE_BLOCK_MARGIN).floor() as i32;
        let x1 = (self.position.x + half_w - INSIDE_BLOCK_MARGIN).ceil() as i32 - 1;
        let y0 = (self.position.y + INSIDE_BLOCK_MARGIN).floor() as i32;
        let y1 = (self.position.y + self.height() - INSIDE_BLOCK_MARGIN).ceil() as i32 - 1;
        let z0 = (self.position.z - half_w + INSIDE_BLOCK_MARGIN).floor() as i32;
        let z1 = (self.position.z + half_w - INSIDE_BLOCK_MARGIN).ceil() as i32 - 1;

        for bx in x0..=x1 {
            for by in y0..=y1 {
                for bz in z0..=z1 {
                    if block_state_table
                        .block_state_data(chunks.get_block_state(bx, by, bz))
                        .id()
                        == "nether_portal"
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Vanilla LocalPlayer.handlePortalTransitionEffect: the overlay ramps up
    /// over 80 ticks inside a portal and decays 4x as fast outside. Returns
    /// true when the rise starts from zero (vanilla plays PORTAL_TRIGGER).
    /// TODO: vanilla also force-closes portal-disallowed screens while rising.
    pub fn tick_portal_effect(&mut self, inside_portal: bool) -> bool {
        self.prev_portal_effect_intensity = self.portal_effect_intensity;
        let mut step = 0.0;
        let mut triggered = false;
        if inside_portal {
            triggered = self.portal_effect_intensity == 0.0;
            step = 0.0125;
        } else if self.portal_effect_intensity > 0.0 {
            step = -0.05;
        }
        self.portal_effect_intensity = (self.portal_effect_intensity + step).clamp(0.0, 1.0);
        triggered
    }

    /// Vanilla LivingEntity.isSleeping: getSleepingPos().isPresent().
    pub fn is_sleeping(&self) -> bool {
        self.sleeping_pos.is_some()
    }

    /// `LivingEntity.onSyncedDataUpdated(SLEEPING_POS)`: `setPosToBed` moves
    /// only the current position, so the camera lerps in. The sleep counter
    /// is left alone; only the server's `startSleepInBed` zeroes it.
    pub fn set_sleeping_pos(&mut self, pos: Option<crate::position::BlockPos>) {
        self.sleeping_pos = pos;
        if let Some(pos) = pos {
            self.position = crate::world::block::sleeping_position(pos).into();
        }
    }

    /// Reconfiguration replaces vanilla's LocalPlayer; the camera, and so the
    /// eye height, carries over.
    pub fn reset_sleep_for_level_teardown(&mut self) {
        self.sleeping_pos = None;
        self.sleep_counter = 0;
    }

    /// Vanilla Player.tick sleep-counter branch: ramps to 100 while sleeping,
    /// then runs 100..110 after waking and resets to 0.
    pub fn tick_sleep(&mut self) {
        if self.is_sleeping() {
            self.sleep_counter = (self.sleep_counter + 1).min(100);
        } else if self.sleep_counter > 0 {
            self.sleep_counter += 1;
            if self.sleep_counter >= 110 {
                self.sleep_counter = 0;
            }
        }
    }

    /// Vanilla client stopSleepInBed(false, _): the counter jumps to 100 so
    /// the fade-out runs from full even on an early wake-up.
    pub fn wake_up(&mut self) {
        self.sleeping_pos = None;
        self.sleep_counter = 100;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_master_blocks_need_creative_and_permission_level_two() {
        let mut player = LocalPlayer::new();
        player.game_mode = 1;
        player.permission_level = 1;
        assert!(!player.can_use_game_master_blocks());
        player.permission_level = 2;
        assert!(player.can_use_game_master_blocks());
        player.game_mode = 0;
        assert!(!player.can_use_game_master_blocks());
    }

    #[test]
    fn local_player_is_removed_at_vanilla_death_tick() {
        let mut player = LocalPlayer::new();
        player.death_time = 18;

        player.tick_death();
        assert_eq!(player.death_time, 19);
        assert!(
            !player.death_animation_finished(),
            "vanilla keeps the local player renderable through death tick 19"
        );

        player.tick_death();
        assert_eq!(player.death_time, 20);
        assert!(
            player.death_animation_finished(),
            "vanilla removes LocalPlayer exactly when deathTime reaches 20"
        );

        player.tick_death();
        assert_eq!(
            player.death_time, 20,
            "removed local players no longer advance their death clock"
        );
    }

    #[test]
    fn death_respawn_resets_local_corpse_state() {
        let mut player = LocalPlayer::new();
        player.death_time = 20;
        player.max_health = 40.0;
        player.health = 0.0;
        player.score = 42;
        player.experience_level = 17;
        player.experience_progress = 0.75;
        player.inventory.set_slot(
            crate::player::inventory::HOTBAR_START,
            pomme_item::ItemStack::Present(pomme_item::ItemStackData::new(
                pomme_registry::builtin::ItemKind::Stone,
                4,
            )),
        );
        player.food = 3;
        player.saturation = 0.0;
        player.velocity = Velocity::new(0.3, -0.4, 0.2);
        player.sprinting = true;
        player.crouching = true;
        player.swimming_pose = true;
        player.flying = true;
        player.eye_height = CROUCH_EYE_HEIGHT;
        player.prev_eye_height = CROUCH_EYE_HEIGHT;
        player.walk_dist = 5.0;
        player.prev_walk_dist = 4.5;
        player.bob = 0.08;
        player.prev_bob = 0.04;
        player.in_water = true;
        player.fluid_height = 0.8;
        player.eyes_in_water = true;
        player.swimming = true;
        player.air_supply = 12;
        player.sleeping_pos = Some(crate::position::BlockPos::new(1, 64, 1));
        player.sleep_counter = 100;

        player.reset_for_respawn(false);

        assert_eq!(player.death_time, 0);
        assert_eq!(
            player.health, 20.0,
            "fresh LocalPlayer health is initialized before kept attributes are copied"
        );
        assert_eq!(player.score, 0);
        assert_eq!(player.experience_level, 0);
        assert_eq!(player.experience_progress, 0.0);
        assert!(matches!(
            player
                .inventory
                .slot(crate::player::inventory::HOTBAR_START),
            pomme_item::ItemStack::Empty
        ));
        assert_eq!(player.food, 20);
        assert_eq!(player.saturation, 5.0);
        assert_eq!(player.velocity, Velocity::default());
        assert!(!player.sprinting);
        assert!(!player.crouching);
        assert!(!player.flying);
        assert_eq!(player.eye_height, STANDING_EYE_HEIGHT);
        assert_eq!(player.prev_eye_height, STANDING_EYE_HEIGHT);
        assert_eq!(player.walk_dist, 0.0);
        assert_eq!(player.prev_walk_dist, 0.0);
        assert_eq!(player.bob, 0.0);
        assert_eq!(player.prev_bob, 0.0);
        assert!(!player.in_water);
        assert_eq!(player.fluid_height, 0.0);
        assert!(!player.eyes_in_water);
        assert!(!player.swimming);
        assert!(!player.swimming_pose);
        assert_eq!(player.air_supply, MAX_AIR_SUPPLY);
        assert!(player.sleeping_pos.is_none());
        assert_eq!(player.sleep_counter, 0);
    }

    #[test]
    fn keep_entity_data_respawn_preserves_only_synced_player_state() {
        let mut player = LocalPlayer::new();
        player.health = 7.0;
        player.absorption = 3.0;
        player.score = 42;
        player.velocity = Velocity::new(0.3, -0.4, 0.2);
        player.look_dir = LookDirection::new(35.0, -12.0);
        player.sprinting = true;
        player.swimming = true;
        player.crouching = true;
        player.swimming_pose = true;
        player.air_supply = 87;
        player.skin_parts = 0x7f;
        player.sleeping_pos = Some(crate::position::BlockPos::new(1, 64, 1));
        player.food = 4;
        player.experience_level = 17;
        player.experience_progress = 0.75;
        player.inventory.set_slot(
            crate::player::inventory::HOTBAR_START,
            pomme_item::ItemStack::Present(pomme_item::ItemStackData::new(
                pomme_registry::builtin::ItemKind::Stone,
                4,
            )),
        );
        player.flying = true;
        player.in_water = true;

        player.reset_for_respawn(true);

        assert_eq!(player.health, 7.0);
        assert_eq!(player.absorption, 3.0);
        assert_eq!(player.score, 42);
        assert_eq!(player.velocity, Velocity::new(0.3, -0.4, 0.2));
        assert_eq!(player.look_dir, LookDirection::new(35.0, -12.0));
        assert!(player.sprinting);
        assert!(player.swimming);
        assert!(player.crouching);
        assert!(player.swimming_pose);
        assert_eq!(player.air_supply, 87);
        assert_eq!(player.skin_parts, 0x7f);
        assert_eq!(
            player.sleeping_pos,
            Some(crate::position::BlockPos::new(1, 64, 1))
        );
        assert_eq!(player.food, 20);
        assert_eq!(player.experience_level, 0);
        assert_eq!(player.experience_progress, 0.0);
        assert!(matches!(
            player
                .inventory
                .slot(crate::player::inventory::HOTBAR_START),
            pomme_item::ItemStack::Empty
        ));
        assert!(!player.flying);
        assert!(!player.in_water);
    }

    #[test]
    fn dead_bob_advances_previous_state_and_decays() {
        let mut player = LocalPlayer::new();
        player.walk_dist = 3.25;
        player.prev_walk_dist = 2.75;
        player.bob = 0.1;
        player.prev_bob = 0.04;
        player.velocity = crate::entity::components::Velocity::new(0.2, 0.0, 0.0);
        player.on_ground = true;

        player.tick_bob(0.0, 0.0, true);

        assert_eq!(
            player.prev_walk_dist, 3.25,
            "dead ticks must advance the walk interpolation endpoint"
        );
        assert_eq!(
            player.walk_dist, 3.25,
            "dead ticks must not add walked distance"
        );
        assert_eq!(
            player.prev_bob, 0.1,
            "dead ticks must advance the bob interpolation endpoint"
        );
        assert!(
            (player.bob - 0.06).abs() < 1e-6,
            "vanilla dead-player bob decays 40% toward zero per tick"
        );
    }

    #[test]
    fn sleeping_pos_moves_to_bed_and_keeps_the_fade_counter() {
        let mut player = LocalPlayer::new();
        let bed = crate::position::BlockPos::new(1, 64, 1);

        player.position = Position::new(8.0, 70.0, -3.0);
        player.prev_position = Position::new(7.0, 70.0, -3.0);
        player.set_sleeping_pos(Some(bed));
        assert_eq!(player.position, Position::new(1.5, 64.6875, 1.5));
        assert_eq!(
            player.prev_position,
            Position::new(7.0, 70.0, -3.0),
            "vanilla setPosToBed updates current position without rewriting old position"
        );
        for _ in 0..40 {
            player.tick_sleep();
        }
        assert_eq!(player.sleep_counter, 40);

        // Repeated synced data while already asleep must not restart the fade.
        player.set_sleeping_pos(Some(bed));
        assert_eq!(player.sleep_counter, 40);

        // A changed SLEEPING_POS still has Vanilla's synced-data repositioning
        // semantics even without an intervening wake.
        let other_bed = crate::position::BlockPos::new(-4, 72, 9);
        player.set_sleeping_pos(Some(other_bed));
        assert_eq!(player.sleep_counter, 40);
        assert_eq!(player.position, Position::new(-3.5, 72.6875, 9.5));

        player.wake_up();
        player.tick_sleep();
        assert_eq!(player.sleep_counter, 101);

        // Only the server zeroes the counter; back in bed mid-fade, the
        // client's `Player.tick` clamps it straight to fully dark.
        player.set_sleeping_pos(Some(bed));
        player.tick_sleep();
        assert_eq!(player.sleep_counter, 100);
    }

    #[test]
    fn sleeping_eye_height_uses_vanilla_camera_smoothing_target() {
        let mut player = LocalPlayer::new();
        player.sleeping_pos = Some(crate::position::BlockPos::new(0, 64, 0));
        player.tick_eye_height();
        assert_eq!(player.prev_eye_height, STANDING_EYE_HEIGHT);
        assert!((player.eye_height - 0.91).abs() < 1e-6);

        player.sleeping_pos = None;
        player.tick_eye_height();
        assert!((player.prev_eye_height - 0.91).abs() < 1e-6);
        assert!((player.eye_height - 1.265).abs() < 1e-6);
    }

    #[test]
    fn reconfiguration_sleep_reset_keeps_the_camera_eye_height() {
        let mut player = LocalPlayer::new();
        player.sleeping_pos = Some(crate::position::BlockPos::new(1, 64, 1));
        player.sleep_counter = 87;
        player.eye_height = 0.3;
        player.reset_sleep_for_level_teardown();
        assert!(player.sleeping_pos.is_none());
        assert_eq!(player.sleep_counter, 0);
        assert_eq!(player.eye_height, 0.3);
    }

    #[test]
    fn snapshot_render_state_clears_stale_interpolation_endpoints() {
        let mut player = LocalPlayer::new();
        player.position = dvec3(10.0, 64.0, -3.0).into();
        player.prev_position = dvec3(9.5, 63.8, -3.0).into();
        player.look_dir = LookDirection::new(35.0, -12.0);
        player.prev_look_dir = LookDirection::new(5.0, 8.0);
        player.eye_height = 1.4;
        player.prev_eye_height = 1.62;

        player.snapshot_render_state();

        assert_eq!(
            player.prev_position, player.position,
            "position interpolation must not replay a prior tick"
        );
        assert_eq!(
            player.prev_look_dir, player.look_dir,
            "look interpolation must start from the current tick state"
        );
        assert_eq!(
            player.prev_eye_height, player.eye_height,
            "eye interpolation must not reuse stale state"
        );
    }

    #[test]
    fn shallow_water_contact_uses_actual_fluid_surface_height() {
        let chunks = crate::world::chunk::ChunkStore::with_origin_chunk();
        let shallow = BlockStateTable::native().find_state("water", &[("level", "7")]);
        chunks.set_block_state(8, 64, 8, shallow, BlockStateTable::native());

        let mut player = LocalPlayer::new();
        player.position = Position::new(8.5, 64.2, 8.5);
        player.update_water_state(&chunks, BlockStateTable::native(), false);
        assert!(
            !player.in_water,
            "level-7 water is only 1/9 block high; feet above its surface are not in water"
        );

        player.position = Position::new(8.5, 64.05, 8.5);
        player.update_water_state(&chunks, BlockStateTable::native(), false);
        assert!(
            player.in_water,
            "feet below the level-7 surface must still register water contact"
        );
    }

    #[test]
    fn passenger_state_clears_shared_swimming_flag() {
        let chunks = crate::world::chunk::ChunkStore::with_origin_chunk();
        let source = BlockStateTable::native().find_state("water", &[("level", "0")]);
        for y in 64..=66 {
            chunks.set_block_state(8, y, 8, source, BlockStateTable::native());
        }

        let mut unmounted = LocalPlayer::new();
        unmounted.position = Position::new(8.5, 64.0, 8.5);
        unmounted.sprinting = true;
        unmounted.swimming = true;
        unmounted.update_water_state(&chunks, BlockStateTable::native(), false);
        assert!(unmounted.swimming);

        let mut mounted = LocalPlayer::new();
        mounted.position = Position::new(8.5, 64.0, 8.5);
        mounted.sprinting = true;
        mounted.swimming = true;
        mounted.update_water_state(&chunks, BlockStateTable::native(), true);
        assert!(
            !mounted.swimming,
            "Entity.updateSwimming clears the shared swimming flag while passenger"
        );
    }

    #[test]
    fn water_flow_is_zero_across_equal_source_levels() {
        let chunks = crate::world::chunk::ChunkStore::with_origin_chunk();
        let source = BlockStateTable::native().find_state("water", &[("level", "0")]);
        for (x, z) in [(8, 8), (8, 7), (9, 8), (8, 9), (7, 8)] {
            chunks.set_block_state(x, 64, z, source, BlockStateTable::native());
        }

        let flow = water_flow_at(
            &chunks,
            BlockStateTable::native(),
            8,
            64,
            8,
            BlockStateTable::native().block_state_data(source).fluid(),
        );
        assert_eq!(flow, glam::DVec3::ZERO);
    }

    #[test]
    fn water_flow_points_toward_lower_neighbor() {
        let chunks = crate::world::chunk::ChunkStore::with_origin_chunk();
        let source = BlockStateTable::native().find_state("water", &[("level", "0")]);
        let lower = BlockStateTable::native().find_state("water", &[("level", "1")]);
        chunks.set_block_state(8, 64, 8, source, BlockStateTable::native());
        chunks.set_block_state(8, 64, 7, source, BlockStateTable::native());
        chunks.set_block_state(9, 64, 8, lower, BlockStateTable::native());
        chunks.set_block_state(8, 64, 9, source, BlockStateTable::native());
        chunks.set_block_state(7, 64, 8, source, BlockStateTable::native());

        let flow = water_flow_at(
            &chunks,
            BlockStateTable::native(),
            8,
            64,
            8,
            BlockStateTable::native().block_state_data(source).fluid(),
        );
        assert_eq!(flow, glam::DVec3::X);
    }

    /// The eye counts up to `getHeightForCamera`: the water's height, or the
    /// whole block for a source under a sturdy face.
    #[test]
    fn eyes_are_in_water_below_its_camera_height() {
        let chunks = crate::world::chunk::ChunkStore::with_origin_chunk();
        let table = BlockStateTable::native();
        let flowing = table.find_state("water", &[("level", "4")]);
        chunks.set_block_state(8, 64, 8, flowing, table);
        // Level 4 is 4/9 of a block.
        assert!(eye_in_water(&chunks, table, glam::dvec3(8.5, 64.4, 8.5)));
        assert!(!eye_in_water(&chunks, table, glam::dvec3(8.5, 64.5, 8.5)));

        let source = table.find_state("water", &[("level", "0")]);
        let stone = table.find_state("stone", &[]);
        chunks.set_block_state(9, 64, 8, source, table);
        assert!(!eye_in_water(&chunks, table, glam::dvec3(9.5, 64.95, 8.5)));
        chunks.set_block_state(9, 65, 8, stone, table);
        assert!(eye_in_water(&chunks, table, glam::dvec3(9.5, 64.95, 8.5)));
    }

    #[test]
    fn falling_water_next_to_sturdy_wall_pulls_downward() {
        let chunks = crate::world::chunk::ChunkStore::with_origin_chunk();
        let falling = BlockStateTable::native().find_state("water", &[("level", "8")]);
        let stone = BlockStateTable::native().find_state("stone", &[]);
        chunks.set_block_state(8, 64, 8, falling, BlockStateTable::native());
        chunks.set_block_state(9, 64, 8, stone, BlockStateTable::native());

        let flow = water_flow_at(
            &chunks,
            BlockStateTable::native(),
            8,
            64,
            8,
            BlockStateTable::native().block_state_data(falling).fluid(),
        );
        assert_eq!(flow, glam::DVec3::NEG_Y);
    }

    #[test]
    fn local_shared_flags_can_clear_swimming_without_clearing_sprint() {
        let mut player = LocalPlayer::new();
        player.sprinting = true;
        player.swimming = true;

        player.sync_shared_flags(0x08);

        assert!(
            player.sprinting,
            "server shared flag bit 3 keeps sprinting set"
        );
        assert!(
            !player.swimming,
            "server shared flag bit 4 must clear the stale local swim latch"
        );
    }

    #[test]
    fn swimming_pose_uses_vanilla_dimensions_and_eye_height() {
        let mut player = LocalPlayer::new();
        player.position = Position::new(0.5, 64.0, 0.5);
        player.swimming_pose = true;
        player.crouching = false;

        assert_eq!(player.height(), SWIMMING_HEIGHT);
        assert_eq!(
            player.bounding_box().max.y - player.bounding_box().min.y,
            SWIMMING_HEIGHT
        );
        assert_eq!(player.target_eye_height(), SWIMMING_EYE_HEIGHT);
    }

    #[test]
    fn bounding_box_tracks_current_crouching_pose() {
        let mut player = LocalPlayer::new();
        player.position = Position::new(0.5, 0.0, 0.5);
        let ceiling = Aabb::new(dvec3(0.0, 1.6, 0.0), dvec3(1.0, 2.0, 1.0));

        player.crouching = false;
        assert!(player.bounding_box().intersects(&ceiling));

        player.crouching = true;
        assert!(!player.bounding_box().intersects(&ceiling));
        assert_eq!(player.bounding_box().max.y, CROUCH_HEIGHT);
    }

    #[test]
    fn hurt_state_matches_vanilla_duration_direction_and_expiry() {
        let mut player = LocalPlayer::new();

        player.apply_server_health(16.0);
        assert_eq!(
            player.hurt_time, 0,
            "first server health sync should not trigger hurt feedback"
        );
        player.apply_server_health(18.0);
        assert_eq!(
            player.hurt_time, 0,
            "health increases should not trigger hurt feedback"
        );
        player.apply_server_health(17.0);
        assert_eq!(
            player.hurt_time, HURT_DURATION,
            "later health decreases should trigger hurt feedback"
        );
        player.hurt_time = 0;

        player.mark_hurt();
        assert_eq!(
            player.hurt_time, HURT_DURATION,
            "damage should start the full hurt timer"
        );
        assert_eq!(
            player.hurt_dir, 0.0,
            "damage events alone must not invent a direction"
        );

        player.animate_hurt(-37.5);
        assert_eq!(
            player.hurt_time, HURT_DURATION,
            "hurt animation should refresh the timer"
        );
        assert_eq!(
            player.hurt_dir, -37.5,
            "hurt animation yaw should be preserved exactly"
        );

        for remaining in (0..HURT_DURATION).rev() {
            player.tick_hurt();
            assert_eq!(
                player.hurt_time, remaining,
                "hurt timer should decrement once per client tick"
            );
        }
        player.tick_hurt();
        assert_eq!(player.hurt_time, 0, "expired hurt timer must not underflow");
    }

    #[test]
    fn hurt_state_is_scoped_to_one_life() {
        let mut player = LocalPlayer::new();
        player.apply_server_health(20.0);
        player.animate_hurt(-37.5);

        player.reset_hurt_state();
        assert_eq!(
            player.hurt_time, 0,
            "a new life should clear the hurt timer"
        );
        assert_eq!(
            player.hurt_dir, 0.0,
            "a new life should clear the hurt direction"
        );

        player.apply_server_health(6.0);
        assert_eq!(
            player.hurt_time, 0,
            "the first health sync of a new life should not trigger hurt feedback"
        );
        player.apply_server_health(5.0);
        assert_eq!(
            player.hurt_time, HURT_DURATION,
            "later decreases in the new life should trigger hurt feedback"
        );
    }
}
