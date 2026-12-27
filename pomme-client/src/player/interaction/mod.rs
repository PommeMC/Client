use std::collections::HashMap;

use glam::{DVec3, Vec3};
use pomme_block::BlockState;
use pomme_item::ItemStackData;
use pomme_item::components::{
    AttackAnimation, BlocksAttacks, ChargedProjectiles, Consumable, EquipmentSlot, Equippable,
    Food, InteractAnimation, ItemUseAnimation, KineticWeapon, MinimumAttackCharge, PiercingWeapon,
    SwingAnimation, UseEffects,
};
pub use pomme_protocol::serverbound::InteractionHand;
use pomme_protocol::serverbound::{BlockHit, GamePacket, PlayerAction as Action};
use pomme_protocol::wire;
use pomme_registry::HolderSet;
use pomme_registry::builtin::{DataComponentKind, EntityKind, ItemKind};

use crate::app::input::{self, InputState};
use crate::attribute::{AttributeKind, AttributeMap};
use crate::audio::{AudioEngine, CATEGORY_BLOCKS, CATEGORY_PLAYERS, CATEGORY_RECORDS, SoundRef};
use crate::entity::components::{LookDirection, Position};
use crate::entity::swing::{
    KINETIC_HIT_FEEDBACK_GAP, NO_KINETIC_HIT, SwingState, modified_duration,
};
use crate::entity::{EntityStore, living_entity_aabb};
use crate::mob_effect::{ActiveMobEffects, MINING_FATIGUE};
use crate::net::registry_holder::RegistryHolder;
use crate::net::sender::PacketSender;
use crate::particle::ParticleStore;
use crate::physics::aabb::{self, Aabb, Axis, Face};
use crate::physics::block_shape::{self, LocalBox};
use crate::physics::movement::view_vector;
use crate::player::entity_interact::{self, Clicker, Leads, Taken, Target};
use crate::player::equip::HandEquip;
use crate::player::inventory::item_resource_name;
use crate::player::item_cooldowns::ItemCooldowns;
use crate::player::item_use::{
    self, BRUSH_USE_DURATION, BUNDLE_USE_DURATION, HELD_USE_DURATION, InstrumentUse,
    SPYGLASS_USE_DURATION,
};
use crate::position::BlockPos;
use crate::recipe::ItemTags;
use crate::renderer::entity_model::SpearTiming;
use crate::renderer::pipelines::held_item::{EatAnim, HandRenderSelection, UseAnim};
use crate::tool::{LegacyMiningEnchantments, stack_tool, sword_instantly_mines_legacy};
use crate::world::block::block_registry::BlockRegistry;
use crate::world::block::model::Direction;
use crate::world::block::render_assets::BlockRenderView;
use crate::world::block::sound::{BlockSounds, block_sounds_for_id};
use crate::world::block::{BlockStateData, BlockStateTable};
use crate::world::chunk::ChunkStore;

mod place_entity;
use place_entity::{
    PlaceWorld, is_boat_item, is_item_frame_item, is_minecart_item, is_spawn_egg_item,
};

const DESTROY_COOLDOWN: u32 = 5;
const MISS_COOLDOWN: u32 = 10;
const USE_DELAY: u32 = 4;
const LODESTONE: &str = "lodestone";
const HOE_TILL_SOUND: &str = "item.hoe.till";
/// Vanilla `Consumable`: no bite effects during the first ~22% of the use,
/// then a burst every 4 ticks.
const CONSUME_EFFECTS_START_FRACTION: f32 = 0.21875;
const CONSUME_EFFECTS_INTERVAL: i32 = 4;
const MAX_FOOD_LEVEL: u32 = 20;
/// `BrushItem.ANIMATION_DURATION`.
const BRUSH_STROKE_TICKS: i32 = 10;
/// `BrushItem.spawnDustParticles`.
const BRUSH_DUST_COUNT: std::ops::Range<usize> = 7..12;
const BRUSH_DUST_SPEED: f64 = 3.0;
const BRUSH_DUST_INSET: f64 = 1.0e-6;

/// `BrushItem.DustParticlesDelta.fromDirection`: the x and z speeds.
fn brush_dust_delta(view: DVec3, face: Direction) -> [f64; 2] {
    match face {
        Direction::Down | Direction::Up => [view.z, -view.x],
        Direction::North => [1.0, -0.1],
        Direction::South => [-1.0, 0.1],
        Direction::West => [-0.1, -1.0],
        Direction::East => [0.1, 1.0],
    }
}
/// `TridentItem.THROW_THRESHOLD_TIME`.
const TRIDENT_THROW_THRESHOLD: i32 = 10;

/// Handles the predicted-break effects need (vanilla level event 2001 spawns
/// break particles alongside the sound).
pub struct BreakEffects<'a> {
    pub particles: &'a mut ParticleStore,
    pub registry: BlockRenderView<'a>,
    pub biome_climate: &'a HashMap<u32, crate::renderer::chunk::mesher::BiomeClimate>,
}

#[derive(Debug, Clone, Copy)]
pub struct BlockHitResult {
    pub block_pos: BlockPos,
    pub face: Direction,
    pub hit_point: DVec3,
}

#[derive(Debug, Clone, Copy)]
pub struct EntityHitResult {
    pub entity_id: i32,
    pub location: DVec3,
    pub entity_pos: DVec3,
}

/// The attack, use and pick key presses queued since the last tick,
/// vanilla's `KeyMapping.clickCount`s.
#[derive(Clone, Copy, Default)]
pub struct Clicks {
    pub attack: u32,
    pub use_item: u32,
    pub pick: u32,
}

#[derive(Debug, Clone, Copy)]
pub enum HitResult {
    Block(BlockHitResult),
    Entity(EntityHitResult),
}

/// A click that fuelled a furnace minecart, which `MinecartFurnace.interact`
/// shrinks the clicking hand's stack for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FuelClick {
    pub entity_id: i32,
    pub hand: InteractionHand,
}

/// What a right click on an entity reads beyond the player's own state.
#[derive(Clone, Copy)]
pub struct EntityUse<'a> {
    /// The local player is a spectator, for whom `MultiPlayerGameMode`'s
    /// `interact` and `useItem` pass.
    pub spectator: bool,
    /// `Player.canUseGameMasterBlocks`.
    pub game_master: bool,
    pub entities: &'a EntityStore,
    pub non_living: &'a crate::entity::non_living::NonLivingStore,
    /// Every vehicle's passengers.
    pub passengers: &'a HashMap<i32, Vec<i32>>,
    /// Each leashed entity's holder.
    pub leash_holders: &'a HashMap<i32, i32>,
    pub player_id: i32,
    pub item_tags: &'a ItemTags,
    /// Whether a tab list entry is in spectator mode.
    pub is_spectator: &'a dyn Fn(&crate::entity::LivingEntity) -> bool,
}

/// Vanilla `InteractionHand.values()`, the order `startUseItem` tries them.
pub const HANDS: [InteractionHand; 2] = [InteractionHand::MainHand, InteractionHand::OffHand];

/// What one hand holds for a right click: its stack and the block it places.
#[derive(Debug, Clone, Copy)]
pub struct HandItem<'a> {
    pub stack: Option<&'a ItemStackData>,
    pub place_block: Option<BlockState>,
    pub worn: Worn<'a>,
    /// Vanilla `Player.getProjectile`: whether the hand's weapon finds ammo.
    pub projectile: bool,
    /// Vanilla `getTridentSpinAttackStrength`.
    pub spin_attack_strength: f32,
    /// A goat horn's instrument.
    pub instrument: Option<&'a InstrumentUse>,
}

/// What a hand's swappable equippable would swap with, vanilla
/// `Equippable.swapWithEquipmentSlot`'s worn stack.
#[derive(Debug, Clone, Copy, Default)]
pub struct Worn<'a> {
    pub stack: Option<&'a ItemStackData>,
    /// Held by a `prevent_armor_change` enchantment outside creative.
    pub locked: bool,
}

/// Vanilla `InteractionResult` as `startUseItem` reads it; `swing` is a
/// `SwingSource.CLIENT` success.
#[derive(Debug, Clone, Copy, PartialEq)]
enum UseResult {
    Success { swing: bool },
    Pass,
    Fail,
}

/// Last server-known state for a locally-predicted block change, matching
/// vanilla `BlockStatePredictionHandler.ServerVerifiedState`.
struct ServerVerifiedState {
    seq: u32,
    state: BlockState,
    player_pos: DVec3,
}

/// An in-progress item use (eating/drinking), vanilla
/// `LivingEntity.useItem` + `useItemRemaining` plus the `Consumable`
/// component data resolved at start.
struct ActiveUse {
    /// Vanilla `LocalPlayer.usingItemHand`.
    hand: InteractionHand,
    kind: ItemKind,
    anim: ItemUseAnimation,
    /// Bundle entries left to drop, predicted like vanilla's local
    /// `removeOne`; `None` unless using a bundle.
    bundle: Option<usize>,
    /// A consumable's periodic sound and crumbs; `None` for other uses.
    consume: Option<ConsumeEffects>,
    use_effects: UseEffects,
    duration: i32,
    /// A spyglass plays a sound when it is lowered.
    lowered_sound: Option<&'static str>,
    /// A trident's spin attack strength, zero without riptide.
    riptide: f32,
    /// Counts down from `duration`; vanilla lets it run negative until the
    /// server completes the use.
    remaining: i32,
}

/// Vanilla `Item.use` for an item that blocks attacks: held up until released.
/// A swappable `equippable` swaps instead.
fn block_use(hand: InteractionHand, stack: &ItemStackData) -> Option<ActiveUse> {
    if swappable(stack).is_some() {
        return None;
    }
    stack.component::<BlocksAttacks>()?;
    Some(ActiveUse::new(
        hand,
        stack,
        ItemUseAnimation::Block,
        HELD_USE_DURATION,
    ))
}

/// Vanilla `BowItem.use`: drawn until released, given ammo or infinite
/// materials, or a failed use.
// TODO: infinite materials are `abilities.instabuild`, which a server can
// set apart from the game mode.
fn bow_use(
    hand: InteractionHand,
    stack: &ItemStackData,
    creative: bool,
    projectile: bool,
) -> Option<ActiveUse> {
    (creative || projectile)
        .then(|| ActiveUse::new(hand, stack, ItemUseAnimation::Bow, HELD_USE_DURATION))
}

impl ActiveUse {
    /// Vanilla `getTicksUsingItem`.
    fn ticks_using(&self) -> i32 {
        self.duration - self.remaining
    }

    /// A plain use of `stack` lasting `duration` ticks.
    fn new(
        hand: InteractionHand,
        stack: &ItemStackData,
        anim: ItemUseAnimation,
        duration: i32,
    ) -> Self {
        Self {
            hand,
            kind: stack.kind,
            anim,
            bundle: None,
            consume: None,
            use_effects: stack.component::<UseEffects>().unwrap_or_default(),
            duration,
            lowered_sound: None,
            riptide: 0.0,
            remaining: duration,
        }
    }
}

/// Vanilla `Consumable.emitParticlesAndSounds`'s inputs.
struct ConsumeEffects {
    sound: SoundRef,
    /// Drinks play their sound quieter and lower.
    drink: bool,
    has_particles: bool,
    /// Atlas key for the crumb particles, e.g. `item/cooked_beef`.
    texture: String,
}

pub struct InteractionState {
    pub target: Option<HitResult>,
    /// The level's border, which `MultiPlayerGameMode` keeps breaking and
    /// using blocks inside of.
    pub world_border: crate::world::border::WorldBorder,
    /// `Player.blockInteractionRange` as the last pick read it.
    block_range: f64,
    seq: u32,
    carried_slot: u8,
    last_teleport_seq: u32,
    pending_predictions: HashMap<BlockPos, ServerVerifiedState>,
    fuel_clicks: Vec<FuelClick>,
    leads_cut: Vec<i32>,
    is_destroying: bool,
    destroy_pos: BlockPos,
    /// Held stack captured when the break started, vanilla `destroyingItem`;
    /// a mid-mine change of item or components restarts the break.
    destroying_item: Option<ItemStackData>,
    destroy_progress: f32,
    destroy_ticks: f32,
    destroy_delay: u32,
    miss_time: u32,
    use_delay: u32,
    using_item: Option<ActiveUse>,
    swing: SwingState,
    /// Ticks since this player's kinetic weapon last landed.
    kinetic_hit_ticks: u32,
    /// Vanilla `Player.attackStrengthTicker`. The companion `itemSwapTicker`
    /// (hand-raise animation) is not tracked.
    attack_strength_ticker: u32,
    /// Vanilla `Player.lastItemInMainHand`; `None` is the empty hand.
    last_item_in_main_hand: Option<ItemStackData>,
    pub item_cooldowns: ItemCooldowns,
    /// The items first person shows.
    pub equip: HandEquip,
    /// Vanilla `Player.itemSwapTicker`.
    item_swap_ticker: u32,
    /// Where riptide works, as of this tick.
    pub in_water_or_rain: bool,
    pub is_passenger: bool,
    pub main_hand_right: bool,
    /// Riptide's push, for the movement tick to apply.
    riptide: Option<f32>,
}

impl InteractionState {
    pub fn new() -> Self {
        Self {
            target: None,
            world_border: Default::default(),
            block_range: 0.0,
            seq: 0,
            // Vanilla `MultiPlayerGameMode.carriedIndex` starts at 0, the slot
            // a fresh inventory selects, so a join sends nothing until it
            // changes.
            carried_slot: 0,
            last_teleport_seq: 0,
            pending_predictions: HashMap::new(),
            fuel_clicks: Vec::new(),
            leads_cut: Vec::new(),
            is_destroying: false,
            destroy_pos: BlockPos {
                x: -1,
                y: -1,
                z: -1,
            },
            destroying_item: None,
            destroy_progress: 0.0,
            destroy_ticks: 0.0,
            destroy_delay: 0,
            miss_time: 0,
            use_delay: 0,
            using_item: None,
            swing: SwingState::default(),
            kinetic_hit_ticks: NO_KINETIC_HIT,
            attack_strength_ticker: 0,
            last_item_in_main_hand: None,
            item_cooldowns: ItemCooldowns::default(),
            equip: HandEquip::default(),
            item_swap_ticker: 0,
            in_water_or_rain: false,
            is_passenger: false,
            main_hand_right: true,
            riptide: None,
        }
    }

    /// Vanilla `retainKnownServerState`: an existing entry only gets its
    /// sequence bumped, since its stored state is already the server's.
    fn retain_known_server_state(&mut self, pos: BlockPos, state: BlockState, player_pos: DVec3) {
        self.pending_predictions
            .entry(pos)
            .and_modify(|v| v.seq = self.seq)
            .or_insert(ServerVerifiedState {
                seq: self.seq,
                state,
                player_pos,
            });
    }

    /// Vanilla `updateKnownServerState`: a server block update for a predicted
    /// position only refreshes the stored state. Returns true if absorbed, in
    /// which case the caller must not apply the update to the world.
    pub fn update_known_server_state(&mut self, pos: &BlockPos, state: BlockState) -> bool {
        if let Some(v) = self.pending_predictions.get_mut(pos) {
            v.state = state;
            true
        } else {
            false
        }
    }

    pub fn on_teleport(&mut self) {
        self.last_teleport_seq = self.seq;
    }

    /// Applies a predicted break locally: remembers the server state for
    /// rollback, clears the block, and plays the break effects.
    #[allow(clippy::too_many_arguments)]
    fn predict_destroy(
        &mut self,
        block_registry: &BlockRegistry,
        pos: BlockPos,
        state: BlockState,
        player_pos: DVec3,
        chunks: &ChunkStore,
        audio: &AudioEngine,
        effects: &mut BreakEffects,
        dirty_chunks: &mut Vec<BlockPos>,
    ) {
        self.retain_known_server_state(pos, state, player_pos);
        chunks.set_block_state(
            pos.x,
            pos.y,
            pos.z,
            BlockState::AIR,
            block_registry.block_state_table(),
        );
        mark_dirty(&pos, dirty_chunks);
        let table = block_registry.block_state_table();
        let id = table.block_state_data(state).id();
        // `BaseFireBlock.spawnDestroyByEntityParticles` does nothing.
        if matches!(id, "fire" | "soul_fire") {
            return;
        }
        play_break_sound_for_id(audio, table, id, pos);
        effects.particles.add_destroy_block_effect(
            pos,
            state,
            effects.registry,
            chunks,
            effects.biome_climate,
        );
    }

    /// Vanilla `endPredictionsUpTo` + `ClientLevel.syncBlockState`: resolves
    /// every prediction up to `seq` to the server-verified state, so rejected
    /// breaks pop back instead of desyncing the world. Returns the position to
    /// snap the player back to when a restored block overlaps them.
    pub fn acknowledge(
        &mut self,
        block_state_table: BlockStateTable,
        seq: u32,
        chunks: &ChunkStore,
        player: Aabb,
        dirty_chunks: &mut Vec<BlockPos>,
    ) -> Option<DVec3> {
        let snap_allowed = self.last_teleport_seq < seq;
        // Keep the lowest block pos among overlapping reverts so the chosen
        // snap is deterministic (HashMap iteration order is not).
        let mut snap_to: Option<((i32, i32, i32), DVec3)> = None;
        self.pending_predictions.retain(|pos, verified| {
            if verified.seq > seq {
                return true;
            }
            let current = chunks.get_block_state(pos.x, pos.y, pos.z);
            if current != verified.state {
                tracing::debug!(
                    "Server did not confirm block change at {pos:?}, reverting to {:?}",
                    verified.state
                );
                chunks.set_block_state(pos.x, pos.y, pos.z, verified.state, block_state_table);
                mark_dirty(pos, dirty_chunks);
                // Full-cube collision, as the engine has no per-shape voxels.
                if snap_allowed
                    && block_state_table
                        .block_state_data(verified.state)
                        .has_collision()
                {
                    let block = Aabb::block(pos.x, pos.y, pos.z);
                    let key = (pos.x, pos.y, pos.z);
                    if block.intersects(&player) && snap_to.is_none_or(|(best, _)| key < best) {
                        snap_to = Some((key, verified.player_pos));
                    }
                }
            }
            false
        });
        snap_to.map(|(_, pos)| pos)
    }

    pub fn destroy_stage(&self) -> Option<(BlockPos, u32)> {
        if !self.is_destroying || self.destroy_progress <= 0.0 {
            return None;
        }
        let stage = (self.destroy_progress * 10.0) as u32;
        Some((self.destroy_pos, stage.min(9)))
    }

    pub fn swing_state(&self) -> &SwingState {
        &self.swing
    }

    /// Vanilla `onKineticHit`: whether this hit gets its own feedback.
    pub fn on_kinetic_hit(&mut self) -> bool {
        let landed = self.kinetic_hit_ticks > KINETIC_HIT_FEEDBACK_GAP;
        if landed {
            self.kinetic_hit_ticks = 0;
        }
        landed
    }

    pub fn kinetic_hit_ticks(&self) -> u32 {
        self.kinetic_hit_ticks
    }

    pub fn arm_swinging(&self) -> bool {
        self.swing.is_animating()
    }

    /// Vanilla `ItemInHandRenderer`'s attack value: the swing for the
    /// swinging hand, 0 for the other.
    pub fn swing_progress(&self, hand: InteractionHand, partial_tick: f32) -> f32 {
        let swinging = self
            .swing
            .current()
            .map_or(InteractionHand::MainHand, |(hand, _)| hand);
        if hand == swinging {
            self.swing.progress(partial_tick)
        } else {
            0.0
        }
    }

    /// Vanilla `LivingEntity.swing`, also from a server swing of this player.
    pub fn start_swing(
        &mut self,
        hand: InteractionHand,
        animation: SwingAnimation,
        effects: &ActiveMobEffects,
    ) {
        self.swing
            .start(hand, animation, modified_duration(animation, effects));
    }

    /// An attack or mining swing, always reported to the server.
    fn swing(
        &mut self,
        sender: &PacketSender,
        held_stack: Option<&ItemStackData>,
        effects: &ActiveMobEffects,
    ) {
        self.start_swing(
            InteractionHand::MainHand,
            attack_animation(held_stack),
            effects,
        );
        sender.send(GamePacket::Punch);
    }

    /// A swing from using an item or entity; see [`send_use_swing`].
    fn swing_use(
        &mut self,
        sender: &PacketSender,
        hand: InteractionHand,
        stack: Option<&ItemStackData>,
        effects: &ActiveMobEffects,
    ) {
        let animation = stack
            .and_then(|stack| stack.component::<InteractAnimation>())
            .unwrap_or_default();
        self.start_swing(hand, animation.0, effects);
        send_use_swing(sender, hand);
    }

    /// Ports vanilla `LocalPlayer.pick`: block raycast first, entity ray
    /// truncated at the block hit, the entity wins only if strictly closer.
    /// An entity hit beyond entity reach is a miss, not a block fallback.
    #[allow(clippy::too_many_arguments)]
    pub fn update_target(
        &mut self,
        block_registry: &BlockRegistry,
        eye_pos: Position,
        look_dir: LookDirection,
        chunks: &ChunkStore,
        entities: &EntityStore,
        non_living: &crate::entity::non_living::NonLivingStore,
        is_spectator: &dyn Fn(&crate::entity::LivingEntity) -> bool,
        same_root_vehicle: &dyn Fn(i32) -> bool,
        attributes: &AttributeMap,
        creative: bool,
        held_item: Option<&str>,
    ) {
        // Vanilla `LocalPlayer.pick`: raycast blocks out to the larger normal
        // interaction range, then filter the winning hit by its own range.
        let (block_reach, entity_reach) =
            interaction_ranges(attributes, creative, block_registry.protocol());
        let max_dist = block_reach.max(entity_reach);
        self.block_range = block_reach;

        let from: DVec3 = eye_pos.into();
        let dir = look_dir.as_vec();
        let block_hit = raycast(
            from,
            dir,
            max_dist as f32,
            chunks,
            block_registry.block_state_table(),
            held_item,
        );

        let block_dist_sq = block_hit
            .map(|h| h.hit_point.distance_squared(from))
            .unwrap_or(max_dist * max_dist);
        let to = from + dir.as_dvec3() * block_dist_sq.sqrt();

        if let Some(hit) = nearest_entity_hit(
            from,
            to,
            entities,
            non_living,
            is_spectator,
            same_root_vehicle,
        ) {
            let dist_sq = hit.location.distance_squared(from);
            if dist_sq < block_dist_sq {
                self.target =
                    (dist_sq < entity_reach * entity_reach).then_some(HitResult::Entity(hit));
                return;
            }
        }

        self.target = block_hit
            .filter(|hit| hit.hit_point.distance_squared(from) < block_reach * block_reach)
            .map(HitResult::Block);
    }

    /// Vanilla `MultiPlayerGameMode.tick` + `Minecraft.handleKeybinds`; runs
    /// before the entity tick, so its packets precede the movement packet.
    #[allow(clippy::too_many_arguments)]
    pub fn tick_actions(
        &mut self,
        block_registry: &BlockRegistry,
        input: &InputState,
        clicks: Clicks,
        chunks: &ChunkStore,
        sender: &PacketSender,
        audio: &AudioEngine,
        player_pos: DVec3,
        player_aabb: Aabb,
        eye_pos: DVec3,
        look: LookDirection,
        on_ground: bool,
        creative: bool,
        food: u32,
        selected_slot: u8,
        hands: [HandItem; 2],
        attributes: &AttributeMap,
        mob_effects: &ActiveMobEffects,
        eyes_in_water: bool,
        legacy_mining: LegacyMiningEnchantments,
        entity_use: EntityUse,
        effects: &mut BreakEffects,
    ) -> Vec<BlockPos> {
        let mut dirty_chunks = Vec::new();
        let held_stack = hands[0].stack;

        // Vanilla `Minecraft.tick`: `rightClickDelay` first, then
        // `gameMode.tick` syncs the carried slot.
        if self.use_delay > 0 {
            self.use_delay -= 1;
        }
        self.ensure_has_sent_carried_item(sender, selected_slot);
        self.tick_brush(sender, audio, chunks, player_pos, eye_pos, look, effects);

        if !input.is_cursor_captured() {
            self.stop_destroying(sender);
            return dirty_chunks;
        }

        let use_item =
            |this: &mut Self, effects: &mut BreakEffects, dirty_chunks: &mut Vec<BlockPos>| {
                let success = this.start_use_item(
                    block_registry,
                    sender,
                    audio,
                    chunks,
                    player_pos,
                    player_aabb,
                    eye_pos,
                    look,
                    hands,
                    food,
                    creative,
                    input.performing_action(input::Action::Sneak),
                    entity_use,
                    mob_effects,
                    effects,
                    dirty_chunks,
                );
                if success {
                    let _ = input.weak_rumble_for_instant();
                }
            };
        // Vanilla `handleKeybinds`: while an item is in use, letting go of
        // use sends RELEASE_USE_ITEM (an early cancel; consumables finish on
        // the server's own timer) and the queued clicks are dropped.
        let mut instant_attack = false;
        if self.using_item.is_some() {
            if !input.performing_action(input::Action::Use) {
                self.release_using_item(sender, audio, player_pos);
            }
        } else {
            for _ in 0..clicks.attack {
                instant_attack |= self.start_attack(
                    block_registry,
                    chunks,
                    sender,
                    audio,
                    input,
                    player_pos,
                    on_ground,
                    creative,
                    held_stack,
                    attributes,
                    mob_effects,
                    eyes_in_water,
                    legacy_mining,
                    effects,
                    &mut dirty_chunks,
                );
            }
            for _ in 0..clicks.use_item {
                use_item(self, effects, &mut dirty_chunks);
            }
            for _ in 0..clicks.pick {
                self.pick_block_or_entity(sender, input.ctrl_held());
            }
        }
        // Holding use repeats it every `rightClickDelay`.
        if input.performing_action(input::Action::Use)
            && self.use_delay == 0
            && self.using_item.is_none()
        {
            use_item(self, effects, &mut dirty_chunks);
        }

        // Vanilla `continueAttack(!instantAttack && keyAttack.isDown())`.
        let attack_down = !instant_attack && input.performing_action(input::Action::Destroy);
        if !attack_down {
            self.miss_time = 0;
        }
        if self.using_item.is_none() {
            if attack_down {
                self.continue_attack(
                    block_registry,
                    chunks,
                    sender,
                    audio,
                    player_pos,
                    on_ground,
                    creative,
                    held_stack,
                    attributes,
                    mob_effects,
                    eyes_in_water,
                    legacy_mining,
                    effects,
                    &mut dirty_chunks,
                );
            } else {
                self.stop_destroying(sender);
            }
        }

        if self.is_destroying {
            let _ = input.strong_rumble_for_tick();
        }

        dirty_chunks
    }

    /// Post-movement player state: `Player.aiStep` swings after
    /// `super.aiStep`, still ahead of LocalPlayer's input/movement packets.
    pub fn tick_player_state(&mut self, cursor_captured: bool, held_stack: Option<&ItemStackData>) {
        // TODO: vanilla sets missTime = 10000 while a screen is open.
        if cursor_captured && self.miss_time > 0 {
            self.miss_time -= 1;
        }
        self.tick_cooldowns(held_stack);
        self.swing.tick();
        self.kinetic_hit_ticks = self.kinetic_hit_ticks.saturating_add(1);
    }

    fn pick_block_or_entity(&self, sender: &PacketSender, include_data: bool) {
        match self.target {
            Some(HitResult::Block(hit)) => sender.send_raw(wire::encode_pick_item_from_block(
                hit.block_pos.x,
                hit.block_pos.y,
                hit.block_pos.z,
                include_data,
            )),
            Some(HitResult::Entity(hit)) => {
                sender.send_raw(wire::encode_pick_item_from_entity(
                    hit.entity_id,
                    include_data,
                ));
            }
            None => {}
        }
    }

    /// Vanilla `Player.tick`: advance the attack cooldown, and reset it when
    /// the main-hand item *type* changes (component or count changes only
    /// refresh the cache); then count the item cooldowns down.
    fn tick_cooldowns(&mut self, held_stack: Option<&ItemStackData>) {
        self.attack_strength_ticker = self.attack_strength_ticker.saturating_add(1);
        self.item_swap_ticker = self.item_swap_ticker.saturating_add(1);
        // Vanilla `ItemStack.matches`: same item, components, and count.
        let matches = same_item_same_components(held_stack, self.last_item_in_main_hand.as_ref())
            && held_stack.map(|s| s.count) == self.last_item_in_main_hand.as_ref().map(|s| s.count);
        if !matches {
            let same_type = match (held_stack, &self.last_item_in_main_hand) {
                (None, None) => true,
                (Some(a), Some(b)) => a.kind == b.kind,
                _ => false,
            };
            if !same_type {
                self.reset_attack_strength_ticker();
            }
            self.last_item_in_main_hand = held_stack.cloned();
        }
        self.item_cooldowns.tick();
    }

    fn reset_attack_strength_ticker(&mut self) {
        self.attack_strength_ticker = 0;
        self.item_swap_ticker = 0;
    }

    /// Vanilla `Player.getItemSwapScale(1.0)`.
    pub fn item_swap_scale(&self, attributes: &AttributeMap) -> f32 {
        ((self.item_swap_ticker as f32 + 1.0) / attack_strength_delay(attributes)).clamp(0.0, 1.0)
    }

    /// Vanilla `Player.getAttackStrengthScale(0.0)` (the HUD passes no
    /// partial tick).
    pub fn attack_strength_scale(&self, delay: f32) -> f32 {
        (self.attack_strength_ticker as f32 / delay).clamp(0.0, 1.0)
    }

    /// Vanilla `Player.cannotAttackWithItem(stack, 0)` (the one call site
    /// passes no tolerance); the ratio is unclamped, unlike the scale.
    fn cannot_attack_with_item(
        &self,
        held: Option<&ItemStackData>,
        attributes: &AttributeMap,
    ) -> bool {
        let required = held
            .and_then(ItemStackData::component::<MinimumAttackCharge>)
            .map_or(0.0, |c| c.value);
        required > 0.0
            && (self.attack_strength_ticker as f32 / attack_strength_delay(attributes)) < required
    }

    /// Vanilla `MultiPlayerGameMode.attack`: in creative, holding the button
    /// on into a block waits the break cooldown.
    fn attack(&mut self, sender: &PacketSender, entity_id: i32, creative: bool) {
        sender.send_raw(wire::encode_attack(entity_id));
        self.reset_attack_strength_ticker();
        if creative {
            self.destroy_delay = DESTROY_COOLDOWN;
        }
    }

    /// Vanilla `Minecraft.startAttack`; returns its `endAttack`, true when the
    /// click broke the block outright.
    #[allow(clippy::too_many_arguments)]
    fn start_attack(
        &mut self,
        block_registry: &BlockRegistry,
        chunks: &ChunkStore,
        sender: &PacketSender,
        audio: &AudioEngine,
        input: &InputState,
        player_pos: DVec3,
        on_ground: bool,
        creative: bool,
        held_stack: Option<&ItemStackData>,
        attributes: &AttributeMap,
        mob_effects: &ActiveMobEffects,
        eyes_in_water: bool,
        legacy_mining: LegacyMiningEnchantments,
        effects: &mut BreakEffects,
        dirty_chunks: &mut Vec<BlockPos>,
    ) -> bool {
        if self.miss_time > 0 {
            return false;
        }

        if self.cannot_attack_with_item(held_stack, attributes) {
            return false;
        }

        if let Some(weapon) = held_stack.and_then(|s| s.component::<PiercingWeapon>()) {
            self.piercing_attack(sender, audio, player_pos, &weapon, held_stack, mob_effects);
            return true;
        }

        let is_air = |pos: BlockPos| {
            block_registry
                .block_state_data(chunks.get_block_state(pos.x, pos.y, pos.z))
                .is_air()
        };
        let hit = match self.target {
            Some(HitResult::Entity(hit)) => {
                self.attack(sender, hit.entity_id, creative);
                self.swing(sender, held_stack, mob_effects);
                let _ = input.weak_rumble_for_instant();
                return false;
            }
            Some(HitResult::Block(hit)) if !is_air(hit.block_pos) => hit,
            // Vanilla's MISS branch, which an air block falls through to.
            _ => {
                // Vanilla `MultiPlayerGameMode.hasMissTime`.
                if !creative {
                    self.miss_time = MISS_COOLDOWN;
                }
                self.reset_attack_strength_ticker();
                self.swing(sender, held_stack, mob_effects);
                return false;
            }
        };

        self.start_destroy_block(
            block_registry,
            hit,
            chunks,
            sender,
            audio,
            player_pos,
            on_ground,
            creative,
            held_stack,
            attributes,
            mob_effects,
            eyes_in_water,
            legacy_mining,
            effects,
            dirty_chunks,
        );
        self.swing(sender, held_stack, mob_effects);
        is_air(hit.block_pos)
    }

    /// Vanilla `MultiPlayerGameMode.piercingAttack`.
    // TODO: `postPiercingAttack`'s lunge enchantment isn't predicted.
    fn piercing_attack(
        &mut self,
        sender: &PacketSender,
        audio: &AudioEngine,
        player_pos: DVec3,
        weapon: &PiercingWeapon,
        held_stack: Option<&ItemStackData>,
        mob_effects: &ActiveMobEffects,
    ) {
        send_action(
            sender,
            Action::Stab,
            BlockPos { x: 0, y: 0, z: 0 },
            Direction::Down,
            0,
        );
        self.attack_strength_ticker = 0;
        self.start_swing(
            InteractionHand::MainHand,
            attack_animation(held_stack),
            mob_effects,
        );
        if let Some(sound) = &weapon.sound {
            audio.play_world_sound(
                &SoundRef::of_item(sound),
                CATEGORY_PLAYERS,
                Position::new(player_pos.x, player_pos.y, player_pos.z),
                1.0,
                1.0,
                fastrand::u64(..),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn continue_attack(
        &mut self,
        block_registry: &BlockRegistry,
        chunks: &ChunkStore,
        sender: &PacketSender,
        audio: &AudioEngine,
        player_pos: DVec3,
        on_ground: bool,
        creative: bool,
        held_stack: Option<&ItemStackData>,
        attributes: &AttributeMap,
        mob_effects: &ActiveMobEffects,
        eyes_in_water: bool,
        legacy_mining: LegacyMiningEnchantments,
        effects: &mut BreakEffects,
        dirty_chunks: &mut Vec<BlockPos>,
    ) {
        if self.miss_time > 0
            || held_stack.is_some_and(|s| s.component::<PiercingWeapon>().is_some())
        {
            return;
        }

        // Vanilla `continueAttack` only mines blocks; holding the button over
        // an entity does not re-attack it.
        let Some(HitResult::Block(hit)) = self.target else {
            self.stop_destroying(sender);
            return;
        };

        let state = chunks.get_block_state(hit.block_pos.x, hit.block_pos.y, hit.block_pos.z);
        if block_registry.block_state_data(state).is_air() {
            self.stop_destroying(sender);
            return;
        }

        self.continue_destroy_block(
            block_registry,
            hit,
            chunks,
            sender,
            audio,
            player_pos,
            on_ground,
            creative,
            held_stack,
            attributes,
            mob_effects,
            eyes_in_water,
            legacy_mining,
            effects,
            dirty_chunks,
        );
        self.swing(sender, held_stack, mob_effects);
    }

    /// Vanilla `Minecraft.startUseItem`: each hand in turn tries the target
    /// and then its own item, stopping at the first success; a failed block
    /// use stops both. Returns `true` if a hand succeeded.
    #[allow(clippy::too_many_arguments)]
    fn start_use_item(
        &mut self,
        block_registry: &BlockRegistry,
        sender: &PacketSender,
        audio: &AudioEngine,
        chunks: &ChunkStore,
        player_pos: DVec3,
        player_aabb: Aabb,
        eye_pos: DVec3,
        look: LookDirection,
        hands: [HandItem; 2],
        food: u32,
        creative: bool,
        sneaking: bool,
        entity_use: EntityUse,
        mob_effects: &ActiveMobEffects,
        effects: &mut BreakEffects,
        dirty_chunks: &mut Vec<BlockPos>,
    ) -> bool {
        if self.is_destroying {
            return false;
        }

        self.use_delay = USE_DELAY;

        let world = PlaceWorld {
            chunks,
            table: block_registry.block_state_table(),
            block_tags: block_registry.tags(),
            entities: entity_use.entities,
            non_living: entity_use.non_living,
            is_spectator: entity_use.is_spectator,
            spectator: entity_use.spectator,
            player_aabb,
        };

        // Vanilla `performUseItemOn`: sneaking with anything in either hand
        // skips the block's own use.
        let suppress_block_use = sneaking && hands.iter().any(|h| h.stack.is_some());
        for (hand, held) in HANDS.into_iter().zip(hands) {
            let result = match self.target {
                // Vanilla `MultiPlayerGameMode.interact`: the packet goes
                // out whatever the entity answers, and an entity that passes
                // leaves the click to `useItem` (a shield raised at a zombie).
                // TODO: the world border isn't checked.
                Some(HitResult::Entity(hit)) => {
                    sender.send_raw(wire::encode_interact(
                        hit.entity_id,
                        hand as u32,
                        hit.location - hit.entity_pos,
                        sneaking,
                    ));
                    if entity_use.spectator {
                        continue;
                    }
                    let golden_dandelion = |h: &HandItem| {
                        h.stack
                            .is_some_and(|stack| stack.kind == ItemKind::GoldenDandelion)
                    };
                    let passengers = entity_use
                        .passengers
                        .get(&hit.entity_id)
                        .map_or(0, Vec::len);
                    let clicker = Clicker {
                        held: held.stack,
                        hand,
                        item_tags: entity_use.item_tags,
                        sneaking,
                        holding_golden_dandelion: hands.iter().any(golden_dandelion),
                        position: player_pos,
                        thundering: entity_use.entities.thundering,
                        game_master: entity_use.game_master,
                        protocol: block_registry.protocol(),
                    };
                    let taken = match entity_use.entities.living.get(&hit.entity_id) {
                        None => entity_use.non_living.get(hit.entity_id).and_then(|entity| {
                            if entity_interact::furnace_takes_fuel(entity, held.stack) {
                                self.fuel_clicks.push(FuelClick {
                                    entity_id: hit.entity_id,
                                    hand,
                                });
                            }
                            entity_interact::non_living_interact(entity, passengers, clicker)
                        }),
                        Some(entity) => {
                            let target = Target {
                                entity,
                                passengers,
                                leads: Leads::of(
                                    hit.entity_id,
                                    entity_use.player_id,
                                    entity_use.leash_holders,
                                    entity_use.entities,
                                    entity_use.non_living,
                                ),
                            };
                            if entity_interact::cuts_leads(target, clicker) {
                                self.leads_cut.push(hit.entity_id);
                            }
                            entity_interact::interact_on(target, clicker)
                        }
                    };
                    match taken {
                        Some(taken) => UseResult::Success {
                            swing: taken == Taken::Swing,
                        },
                        None => UseResult::Pass,
                    }
                }
                Some(HitResult::Block(hit)) => self.use_item_on(
                    block_registry,
                    sender,
                    audio,
                    &world,
                    hit,
                    hand,
                    held.place_block,
                    held.stack,
                    entity_use.item_tags,
                    suppress_block_use,
                    blocking_intent(hand, hands[1].stack, sneaking),
                    player_pos,
                    player_aabb,
                    look,
                    dirty_chunks,
                ),
                None => UseResult::Pass,
            };
            // A passing block use falls through to `useItem`, which is how
            // eating at the ground works.
            let on_block = matches!(self.target, Some(HitResult::Block(_)));
            let mut used_item = false;
            let result = match (result, held.stack) {
                (UseResult::Fail, _) => return false,
                (UseResult::Pass, Some(stack)) if !entity_use.spectator => {
                    used_item = true;
                    self.use_item(
                        sender, audio, &world, player_pos, eye_pos, look, hand, stack, held, food,
                        creative, effects,
                    )
                }
                (result, _) => result,
            };
            if let UseResult::Success { swing } = result {
                // `Minecraft.startUseItem` lowers the hand for any item use,
                // and for a block use that changes the stack's count.
                // TODO: only block placing predicts a count change, not spawn
                // eggs, boats or the other consuming `useOn`s.
                if used_item
                    || (on_block
                        && swing
                        && held.stack.is_some()
                        && (creative || held.place_block.is_some()))
                {
                    self.equip.item_used(hand);
                }
                if swing {
                    self.swing_use(sender, hand, held.stack, mob_effects);
                }
                return true;
            }
        }
        false
    }

    /// Vanilla `MultiPlayerGameMode.useItemOn`: the block's own use (main
    /// hand only, as `useWithoutItem`) and then the item's placement.
    #[allow(clippy::too_many_arguments)]
    fn use_item_on(
        &mut self,
        block_registry: &BlockRegistry,
        sender: &PacketSender,
        audio: &AudioEngine,
        world: &PlaceWorld,
        hit: BlockHitResult,
        hand: InteractionHand,
        place_block: Option<BlockState>,
        held: Option<&ItemStackData>,
        item_tags: &ItemTags,
        suppress_block_use: bool,
        blocking_intent: bool,
        player_pos: DVec3,
        player_aabb: Aabb,
        look: LookDirection,
        dirty_chunks: &mut Vec<BlockPos>,
    ) -> UseResult {
        if !self.world_border.contains_block(hit.block_pos) {
            return UseResult::Fail;
        }
        let chunks = world.chunks;
        self.seq += 1;
        sender.send(GamePacket::UseItemOn {
            hand,
            hit: BlockHit {
                pos: hit.block_pos.into(),
                direction: hit.face.into(),
                location: hit.hit_point,
                // TODO: true when the ray started inside the shape, which
                // scaffolding placement reads.
                inside: false,
                world_border: false,
            },
            sequence: self.seq as i32,
        });
        let table = block_registry.block_state_table();
        let target = chunks.get_block_state(hit.block_pos.x, hit.block_pos.y, hit.block_pos.z);
        let data = block_registry.block_state_data(target);
        let id = data.id();
        if !suppress_block_use {
            if id == "lectern"
                && let Some(result) = lectern_use(data, hand, held, item_tags)
            {
                return result;
            }
            let main_hand = hand == InteractionHand::MainHand;
            if main_hand && use_succeeds(id) {
                return UseResult::Success { swing: true };
            }
            if main_hand
                && opens_by_hand(id)
                && let Some(open) = data.properties().get("open")
                && let Some(toggled) = table.with_property(
                    target,
                    "open",
                    if open == "true" { "false" } else { "true" },
                )
            {
                self.predict_replace(
                    table,
                    hit.block_pos,
                    toggled,
                    chunks,
                    player_pos,
                    dirty_chunks,
                );
                if id.ends_with("_door") {
                    self.predict_door_partner(
                        table,
                        hit.block_pos,
                        data,
                        toggled,
                        chunks,
                        player_pos,
                        dirty_chunks,
                    );
                }
                play_block_sound(
                    audio,
                    &open_close_sound(id, open != "true"),
                    hit.block_pos,
                    1.0,
                    fastrand::f32() * 0.1 + 0.9,
                );
                return UseResult::Success { swing: true };
            }
            // Vanilla `AbstractBedBlock.useWithoutItem`: `SUCCESS_SERVER` on
            // the client, which ends the click unswung, so no item use or
            // off-hand packet follows the server's teleport into the bed.
            if main_hand && id.ends_with("_bed") {
                return UseResult::Success { swing: false };
            }
        }
        // Vanilla `performUseItemOn`: an item on cooldown passes before
        // `useOn`.
        if held.is_some_and(|stack| self.item_cooldowns.is_on_cooldown(stack)) {
            return UseResult::Pass;
        }
        // TODO: other `Item.useOn` successes (axes, shovels, flint and steel,
        // bone meal, paintings, ...) pass here and fall through to `useItem`.
        if let Some(stack) = held
            && let Some(result) = self.item_use_on(
                world,
                audio,
                hit,
                stack,
                hand,
                id,
                blocking_intent,
                player_pos,
                dirty_chunks,
            )
        {
            return result;
        }
        if place_block.is_none() {
            return UseResult::Pass;
        }
        self.predict_place(
            block_registry.block_state_table(),
            audio,
            hit,
            place_block,
            chunks,
            player_pos,
            player_aabb,
            look,
            dirty_chunks,
        );
        UseResult::Success { swing: true }
    }

    /// The clicks that fuelled a furnace minecart since the last call.
    pub fn take_fuel_clicks(&mut self) -> Vec<FuelClick> {
        std::mem::take(&mut self.fuel_clicks)
    }

    /// The entities whose leads were cut since the last call.
    pub fn take_leads_cut(&mut self) -> Vec<i32> {
        std::mem::take(&mut self.leads_cut)
    }

    /// Vanilla `Item.useOn` for the items whose client-side result is a
    /// success: a spawn egg, an item frame, a minecart on a rail, a compass on
    /// a lodestone and a hoe's block transformer, which is predicted. `None`
    /// leaves the click to the item's use.
    // TODO: `SpawnEggItem.useOn` fails for an entity type `EntityType.canSpawn`
    // turns down: one the server's feature flags disable, or a monster on
    // Peaceful. Neither the flags nor the difficulty are kept.
    #[allow(clippy::too_many_arguments)]
    fn item_use_on(
        &mut self,
        world: &PlaceWorld,
        audio: &AudioEngine,
        hit: BlockHitResult,
        stack: &ItemStackData,
        hand: InteractionHand,
        target_id: &str,
        blocking_intent: bool,
        player_pos: DVec3,
        dirty_chunks: &mut Vec<BlockPos>,
    ) -> Option<UseResult> {
        // `BrushItem.useOn` only consumes the click.
        if stack.kind == ItemKind::Brush {
            self.start_using(hand, stack, ItemUseAnimation::Brush, BRUSH_USE_DURATION);
            return Some(UseResult::Success { swing: false });
        }
        let item = item_resource_name(stack.kind);
        let success = Some(UseResult::Success { swing: true });
        if is_spawn_egg_item(&item) {
            return success;
        }
        if is_item_frame_item(&item) {
            return Some(self.item_frame_use_on(world, hit));
        }
        if is_minecart_item(&item) {
            return Some(self.minecart_use_on(world, hit));
        }
        if item == "compass" && target_id == LODESTONE {
            return success;
        }
        if !transforms_as_hoe(stack) || blocking_intent {
            return None;
        }
        let tilled = hoe_transform(world, hit.block_pos, hit.face, target_id)?;
        let state = world.table.state_with(tilled, &[])?;
        self.predict_replace(
            world.table,
            hit.block_pos,
            state,
            world.chunks,
            player_pos,
            dirty_chunks,
        );
        play_block_sound(audio, HOE_TILL_SOUND, hit.block_pos, 1.0, 1.0);
        success
    }

    /// Vanilla `DoorBlock.updateShape`: the other half of a door copies the
    /// clicked half's `open` as soon as it is set.
    #[allow(clippy::too_many_arguments)]
    fn predict_door_partner(
        &mut self,
        table: BlockStateTable,
        pos: BlockPos,
        clicked: &BlockStateData,
        toggled: BlockState,
        chunks: &ChunkStore,
        player_pos: DVec3,
        dirty_chunks: &mut Vec<BlockPos>,
    ) {
        let (dy, other_half) = match clicked.properties().get("half") {
            Some("lower") => (1, "upper"),
            Some("upper") => (-1, "lower"),
            _ => return,
        };
        let partner = BlockPos::new(pos.x, pos.y + dy, pos.z);
        let state = chunks.get_block_state(partner.x, partner.y, partner.z);
        let data = table.block_state_data(state);
        let open = table.block_state_data(toggled).properties().get("open");
        if data.id() == clicked.id()
            && data.properties().get("half") == Some(other_half)
            && let Some(open) = open
            && let Some(state) = table.with_property(state, "open", open)
        {
            self.predict_replace(table, partner, state, chunks, player_pos, dirty_chunks);
        }
    }

    /// Writes a predicted block over `pos`, remembering the server's state
    /// there for `acknowledge` to restore if the server disagrees.
    fn predict_replace(
        &mut self,
        table: BlockStateTable,
        pos: BlockPos,
        state: BlockState,
        chunks: &ChunkStore,
        player_pos: DVec3,
        dirty_chunks: &mut Vec<BlockPos>,
    ) {
        let known = chunks.get_block_state(pos.x, pos.y, pos.z);
        self.retain_known_server_state(pos, known, player_pos);
        chunks.set_block_state(pos.x, pos.y, pos.z, state, table);
        mark_dirty(&pos, dirty_chunks);
    }

    /// Vanilla `MultiPlayerGameMode.useItem` + `Item.use`: sends
    /// `ServerboundUseItem` for any held item (the server decides what it
    /// does) and predicts the result, beginning the local use timer when the
    /// item is consumable and edible right now. An item on cooldown still
    /// sends the packet but does nothing.
    #[allow(clippy::too_many_arguments)]
    fn use_item(
        &mut self,
        sender: &PacketSender,
        audio: &AudioEngine,
        world: &PlaceWorld,
        player_pos: DVec3,
        eye_pos: DVec3,
        look: LookDirection,
        hand: InteractionHand,
        stack: &ItemStackData,
        held: HandItem,
        food: u32,
        creative: bool,
        effects: &mut BreakEffects,
    ) -> UseResult {
        self.seq += 1;
        sender.send(GamePacket::UseItem {
            hand,
            sequence: self.seq as i32,
            y_rot: look.y_rot_deg(),
            x_rot: look.x_rot_deg(),
        });
        if self.item_cooldowns.is_on_cooldown(stack) {
            return UseResult::Pass;
        }

        let item = item_resource_name(stack.kind);
        let view = look.as_vec().as_dvec3();
        if is_boat_item(&item) {
            return self.boat_use(world, stack, eye_pos, view);
        }
        if is_spawn_egg_item(&item) {
            return self.spawn_egg_use(world, eye_pos, view);
        }

        match stack.kind {
            ItemKind::Crossbow => {
                // A loaded one fires, which only the server does.
                if !is_charged_crossbow(stack) {
                    if !(creative || held.projectile) {
                        return UseResult::Fail;
                    }
                    self.start_using(hand, stack, ItemUseAnimation::Crossbow, HELD_USE_DURATION);
                }
                return UseResult::Success { swing: false };
            }
            ItemKind::Trident => {
                if stack.next_damage_will_break()
                    || held.spin_attack_strength > 0.0 && !self.in_water_or_rain
                {
                    return UseResult::Fail;
                }
                self.start_using(hand, stack, ItemUseAnimation::Trident, HELD_USE_DURATION);
                if let Some(active) = &mut self.using_item {
                    active.riptide = held.spin_attack_strength;
                }
                return UseResult::Success { swing: false };
            }
            ItemKind::Spyglass => {
                play_self_sound(audio, "item.spyglass.use", 1.0, player_pos);
                self.start_using(
                    hand,
                    stack,
                    ItemUseAnimation::Spyglass,
                    SPYGLASS_USE_DURATION,
                );
                if let Some(active) = &mut self.using_item {
                    active.lowered_sound = Some("item.spyglass.stop_using");
                }
                return UseResult::Success { swing: false };
            }
            ItemKind::GoatHorn => {
                let Some(horn) = held.instrument else {
                    return UseResult::Fail;
                };
                self.start_using(hand, stack, ItemUseAnimation::TootHorn, horn.duration);
                audio.play_world_sound(
                    &horn.sound,
                    CATEGORY_RECORDS,
                    Position::new(player_pos.x, player_pos.y, player_pos.z),
                    horn.volume,
                    1.0,
                    fastrand::u64(..),
                );
                if horn.duration > 0 {
                    self.item_cooldowns.add(stack, horn.duration);
                }
                return UseResult::Success { swing: false };
            }
            _ => {}
        }

        if stack.kind == ItemKind::Bow {
            let Some(draw) = bow_use(hand, stack, creative, held.projectile) else {
                return UseResult::Fail;
            };
            self.using_item = Some(draw);
            return UseResult::Success { swing: false };
        }

        // `BundleItem`: a 200-tick use.
        if crate::ui::bundle::is_bundle(stack) {
            if let Some(contents) = crate::ui::bundle::contents(stack) {
                self.using_item = Some(ActiveUse {
                    bundle: Some(contents.items.len()),
                    ..ActiveUse::new(hand, stack, ItemUseAnimation::Bundle, BUNDLE_USE_DURATION)
                });
            }
            return UseResult::Success { swing: true };
        }

        let Some(consumable) = stack.component::<Consumable>() else {
            if let Some(block) = block_use(hand, stack) {
                self.using_item = Some(block);
            } else if swappable(stack).is_none()
                && let Some(weapon) = stack.component::<KineticWeapon>()
            {
                self.start_using(hand, stack, ItemUseAnimation::Spear, HELD_USE_DURATION);
                if let Some(sound) = &weapon.sound {
                    play_self_sound(
                        audio,
                        SoundRef::of_item(sound).event_name(),
                        1.0,
                        player_pos,
                    );
                }
                return UseResult::Success { swing: false };
            }
            return item_use_result(stack, held.worn);
        };
        // Vanilla `Consumable.canConsume` → `Player.canEat`: food needs
        // hunger unless it can always be eaten; creative players (vanilla
        // invulnerable) always can. Non-food consumables have no gate.
        if let Some(f) = stack.component::<Food>()
            && !(creative || f.can_always_eat || food < MAX_FOOD_LEVEL)
        {
            return UseResult::Fail;
        }

        let duration = (consumable.consume_seconds * 20.0) as i32;
        let consume = ConsumeEffects {
            sound: SoundRef::of_item(&consumable.sound),
            drink: consumable.animation == ItemUseAnimation::Drink,
            has_particles: consumable.has_consume_particles,
            texture: crate::particle::item_particle_texture(stack.kind),
        };
        if duration > 0 {
            self.using_item = Some(ActiveUse {
                consume: Some(consume),
                ..ActiveUse::new(hand, stack, consumable.animation, duration)
            });
        } else {
            // Vanilla `Consumable.startConsuming`: a zero-duration consumable
            // skips the use timer and consumes on the spot (`onConsume`).
            emit_consume_effects(
                &consume,
                16,
                audio,
                effects.particles,
                player_pos,
                eye_pos,
                look,
            );
        }
        UseResult::Success { swing: false }
    }

    fn start_using(
        &mut self,
        hand: InteractionHand,
        stack: &ItemStackData,
        anim: ItemUseAnimation,
        duration: i32,
    ) {
        self.using_item = Some(ActiveUse::new(hand, stack, anim, duration));
    }

    /// Vanilla `BrushItem.onUseTick`'s sound, and its release off a block.
    #[allow(clippy::too_many_arguments)]
    fn tick_brush(
        &mut self,
        sender: &PacketSender,
        audio: &AudioEngine,
        chunks: &ChunkStore,
        player_pos: DVec3,
        eye_pos: DVec3,
        look: LookDirection,
        effects: &mut BreakEffects,
    ) {
        let Some((elapsed, hand)) = self
            .using_item
            .as_ref()
            .filter(|active| active.kind == ItemKind::Brush)
            .map(|active| (active.ticks_using(), active.hand))
        else {
            return;
        };
        let Some(HitResult::Block(hit)) = &self.target else {
            self.release_using_item(sender, audio, player_pos);
            return;
        };
        if elapsed % BRUSH_STROKE_TICKS != BRUSH_STROKE_TICKS / 2 {
            return;
        }
        let pos = hit.block_pos;
        let state = chunks.get_block_state(pos.x, pos.y, pos.z);
        let table = effects.registry.block_state_table();
        // `BrushItem.spawnDustParticles`.
        let brushes_right = (hand == InteractionHand::MainHand) == self.main_hand_right;
        let flip = if brushes_right { 1.0 } else { -1.0 };
        let view = view_vector(look.x_rot_deg(), look.y_rot_deg());
        let [dx, dz] = brush_dust_delta(view, hit.face);
        let mut at = hit.hit_point;
        match hit.face {
            Direction::West => at.x -= BRUSH_DUST_INSET,
            Direction::North => at.z -= BRUSH_DUST_INSET,
            _ => {}
        }
        let shown = !table.block_state_data(state).is_invisible();
        for _ in 0..(if shown {
            fastrand::usize(BRUSH_DUST_COUNT)
        } else {
            0
        }) {
            let speed = DVec3::new(
                dx * flip * BRUSH_DUST_SPEED * fastrand::f64(),
                0.0,
                dz * flip * BRUSH_DUST_SPEED * fastrand::f64(),
            );
            effects.particles.add_block_particle(
                at,
                speed,
                state,
                effects.registry,
                chunks,
                effects.biome_climate,
                eye_pos,
            );
        }
        // `BrushableBlock.getBrushSound`.
        let sound = match table.block_state_data(state).id() {
            "suspicious_sand" => "item.brush.brushing.sand",
            "suspicious_gravel" => "item.brush.brushing.gravel",
            _ => "item.brush.brushing.generic",
        };
        play_block_sound(audio, sound, pos, 1.0, 1.0);
    }

    /// A respawn constructs a fresh LocalPlayer in vanilla. Reset only the
    /// transient player-owned animation/use state that Pomme keeps inside the
    /// longer-lived interaction controller; block prediction/sequences remain.
    pub fn reset_player_transients_for_respawn(&mut self) {
        self.using_item = None;
        self.swing = SwingState::default();
        self.reset_attack_strength_ticker();
        self.last_item_in_main_hand = None;
        // The new `LocalPlayer` starts with no cooldowns.
        self.item_cooldowns = ItemCooldowns::default();
    }

    /// Client `LivingEntity.onSyncedDataUpdated(DATA_LIVING_ENTITY_FLAGS)`:
    /// when the server clears the using-item bit, discard the local use state
    /// immediately.
    pub fn sync_using_item_flag(&mut self, is_using: bool) {
        // TODO: vanilla also starts a use when the bit turns on with none
        // active (a server-initiated use); pomme only starts uses from its own
        // UseItem send.
        if !is_using {
            self.using_item = None;
        }
    }

    /// `LivingEntity.tick` → `updatingUsingItem`, which runs before `aiStep`
    /// (so before movement), dead or alive: only an already-active use
    /// advances.
    #[allow(clippy::too_many_arguments)]
    pub fn tick_using_item(
        &mut self,
        hand_stacks: [Option<&ItemStackData>; 2],
        sender: &PacketSender,
        audio: &AudioEngine,
        player_pos: DVec3,
        eye_pos: DVec3,
        look: LookDirection,
        mob_effects: &ActiveMobEffects,
        effects: &mut BreakEffects,
    ) {
        self.update_using_item(
            hand_stacks,
            sender,
            audio,
            player_pos,
            eye_pos,
            look,
            mob_effects,
            effects,
        );
    }

    /// Remaining dead-player `Player.tick` state. Swing animation belongs to
    /// `Player.aiStep` and therefore stops on the tick-20 removal tick, while
    /// attack-strength ticking happens after `super.tick` and still advances
    /// once on that final local-player tick.
    pub fn tick_dead_player_state(
        &mut self,
        held_stack: Option<&ItemStackData>,
        advance_swing: bool,
    ) {
        if advance_swing {
            self.swing.tick();
            self.kinetic_hit_ticks = self.kinetic_hit_ticks.saturating_add(1);
        }
        self.tick_cooldowns(held_stack);
    }

    /// Per-tick item-use heartbeat, vanilla `LivingEntity.updatingUsingItem`
    /// / `updateUsingItem`: stop silently if the used hand's stack changed,
    /// emit the periodic bite sound/particles, count the timer down.
    /// Completion is server-authoritative (entity event 9 →
    /// `complete_using`); the timer just runs negative until the server
    /// acts.
    #[allow(clippy::too_many_arguments)]
    fn update_using_item(
        &mut self,
        hand_stacks: [Option<&ItemStackData>; 2],
        sender: &PacketSender,
        audio: &AudioEngine,
        player_pos: DVec3,
        eye_pos: DVec3,
        look: LookDirection,
        mob_effects: &ActiveMobEffects,
        effects: &mut BreakEffects,
    ) {
        let Some(active) = &self.using_item else {
            return;
        };
        let held_stack = hand_stacks[active.hand as usize];
        if held_stack.map(|s| s.kind) != Some(active.kind) {
            self.using_item = None;
            return;
        }
        // `BundleItem.onUseTick`: the first tick, then every other tick after
        // the tenth, drops one entry (`removeOne`'s sound, `Player.drop`'s
        // client swing). The server's copy of the stack catches up the count.
        let drop_tick = active.remaining == active.duration
            || active.remaining < active.duration - 10 && active.remaining % 2 == 0;
        if active.bundle.is_some() && drop_tick {
            let held = held_stack
                .and_then(crate::ui::bundle::contents)
                .map_or(0, |c| c.items.len());
            let dropped = self
                .using_item
                .as_mut()
                .and_then(|a| a.bundle.as_mut())
                .is_some_and(|left| {
                    *left = (*left).min(held);
                    let dropped = *left > 0;
                    *left = left.saturating_sub(1);
                    dropped
                });
            if dropped {
                crate::ui::bundle::Sound::RemoveOne.play(audio, player_pos.into());
                self.swing(sender, None, mob_effects);
            }
        }
        let Some(active) = &self.using_item else {
            return;
        };
        // `Consumable.shouldEmitParticlesAndSounds`.
        let elapsed = active.ticks_using();
        let wait = (active.duration as f32 * CONSUME_EFFECTS_START_FRACTION) as i32;
        if let Some(consume) = &active.consume
            && elapsed > wait
            && active.remaining % CONSUME_EFFECTS_INTERVAL == 0
        {
            emit_consume_effects(
                consume,
                5,
                audio,
                effects.particles,
                player_pos,
                eye_pos,
                look,
            );
        }
        if let Some(active) = &mut self.using_item {
            active.remaining -= 1;
        }
    }

    /// Vanilla `MultiPlayerGameMode.releaseUsingItem`: an early release just
    /// cancels a consume; nothing finishes on release for food.
    fn release_using_item(
        &mut self,
        sender: &PacketSender,
        audio: &AudioEngine,
        player_pos: DVec3,
    ) {
        send_action(
            sender,
            Action::ReleaseUseItem,
            BlockPos { x: 0, y: 0, z: 0 },
            Direction::Down,
            0,
        );
        // `TridentItem.releaseUsing`'s launch.
        if let Some(active) = &self.using_item
            && active.riptide > 0.0
            && active.ticks_using() >= TRIDENT_THROW_THRESHOLD
            && self.in_water_or_rain
            && !self.is_passenger
        {
            self.riptide = Some(active.riptide);
        }
        self.stop_using(audio, player_pos);
    }

    pub fn take_riptide(&mut self) -> Option<f32> {
        self.riptide.take()
    }

    /// Ends the use as `releaseUsing` and `finishUsingItem` do.
    fn stop_using(&mut self, audio: &AudioEngine, player_pos: DVec3) -> Option<ActiveUse> {
        let active = self.using_item.take()?;
        if let Some(sound) = active.lowered_sound {
            play_self_sound(audio, sound, 1.0, player_pos);
        }
        Some(active)
    }

    /// Client `LivingEntity.completeUsingItem` (entity event 9) →
    /// `Consumable.onConsume`: the final 16-crumb burst plus one more consume
    /// sound. Food, saturation, the burp, and the shrunk stack all arrive as
    /// separate server packets.
    pub fn complete_using(
        &mut self,
        audio: &AudioEngine,
        particles: &mut ParticleStore,
        player_pos: DVec3,
        eye_pos: DVec3,
        look: LookDirection,
    ) {
        // Only a `Consumable` plays anything on finishing.
        if let Some(active) = self.stop_using(audio, player_pos)
            && let Some(consume) = &active.consume
        {
            emit_consume_effects(consume, 16, audio, particles, player_pos, eye_pos, look);
        }
    }

    /// Vanilla `LocalPlayer.itemUseSpeedMultiplier`: the in-use item's
    /// `UseEffects` movement-input scale (1.0 when nothing is in use).
    pub fn use_speed_multiplier(&self) -> f32 {
        self.using_item
            .as_ref()
            .map_or(1.0, |a| a.use_effects.speed_multiplier)
    }

    /// The hand in use and `getTicksUsingItem(partialTick)`.
    pub fn using_ticks(&self, partial_tick: f32) -> Option<(InteractionHand, f32)> {
        self.using_item
            .as_ref()
            .map(|active| (active.hand, active.ticks_using() as f32 + partial_tick))
    }

    /// Vanilla `LivingEntity.isUsingItem`.
    #[cfg(feature = "test-harness")]
    pub fn is_using_item(&self) -> bool {
        self.using_item.is_some()
    }

    /// Vanilla `LocalPlayer.isSlowDueToUsingItem`, which gates sprinting.
    pub fn slow_due_to_using_item(&self) -> bool {
        self.using_item
            .as_ref()
            .is_some_and(|a| !a.use_effects.can_sprint)
    }

    /// Which hands first person draws for these held stacks.
    pub fn hands_to_render(
        &self,
        main: Option<&ItemStackData>,
        off: Option<&ItemStackData>,
    ) -> HandRenderSelection {
        let using = self
            .using_item
            .as_ref()
            .map(|active| (active.hand, active.kind));
        // `Player.isScoping` hides both hands.
        if using.is_some_and(|(_, kind)| kind == ItemKind::Spyglass) {
            return HandRenderSelection::NONE;
        }
        hand_render_selection(main, off, using)
    }

    /// The use of `hand`'s stack, as its item model reads it.
    pub fn item_use(
        &self,
        hand: InteractionHand,
    ) -> Option<crate::world::block::item_model::ItemUse> {
        let active = self
            .using_item
            .as_ref()
            .filter(|active| active.hand == hand)?;
        Some(crate::world::block::item_model::ItemUse {
            duration: active.duration,
            remaining: active.remaining,
        })
    }

    /// First-person use-animation state for the held-item renderer: `None`
    /// unless `hand`, holding `stack`, is in use with ticks remaining.
    pub fn use_animation(
        &self,
        hand: InteractionHand,
        partial_tick: f32,
        stack: Option<&ItemStackData>,
        registries: &RegistryHolder,
    ) -> Option<UseAnim> {
        let active = self.using_item.as_ref()?;
        if active.hand != hand || active.remaining <= 0 {
            return None;
        }
        let time_held = active.duration as f32 - (active.remaining as f32 - partial_tick + 1.0);
        Some(match active.anim {
            ItemUseAnimation::Eat | ItemUseAnimation::Drink => UseAnim::Eat(EatAnim {
                curr_usage_time: active.remaining as f32 - partial_tick + 1.0,
                duration: active.duration as f32,
            }),
            ItemUseAnimation::Block => UseAnim::Block,
            ItemUseAnimation::Bow => UseAnim::Bow { time_held },
            ItemUseAnimation::Trident => UseAnim::Trident { time_held },
            ItemUseAnimation::Crossbow => UseAnim::Crossbow {
                time_held,
                charge_duration: item_use::crossbow_charge_duration(stack?, registries) as f32,
            },
            ItemUseAnimation::Brush => UseAnim::Brush {
                remaining: active.remaining,
                partial_tick,
            },
            ItemUseAnimation::Bundle => UseAnim::Bundle,
            ItemUseAnimation::Spear => match stack?.component::<KineticWeapon>() {
                Some(weapon) => UseAnim::Spear {
                    time_held,
                    weapon: SpearTiming::new(&weapon),
                    ticks_since_hit: self.kinetic_hit_ticks as f32 + partial_tick,
                },
                None => UseAnim::Still,
            },
            _ => UseAnim::Still,
        })
    }

    /// How long a bow has been drawn, which narrows the FOV.
    pub fn bow_draw_ticks(&self) -> Option<i32> {
        self.using_item
            .as_ref()
            .filter(|active| active.kind == ItemKind::Bow)
            .map(ActiveUse::ticks_using)
    }

    /// Predicts placement locally for unambiguous single-state blocks,
    /// mirroring `predict_destroy`: stores air for rollback, writes the
    /// block, and marks it for remesh. `acknowledge` reverts it if the
    /// server doesn't confirm. Skips anything not clearly placeable so the
    /// worst case is just no prediction.
    #[allow(clippy::too_many_arguments)]
    fn predict_place(
        &mut self,
        block_state_table: BlockStateTable,
        audio: &AudioEngine,
        hit: BlockHitResult,
        place_block: Option<BlockState>,
        chunks: &ChunkStore,
        player_pos: DVec3,
        player_aabb: Aabb,
        look: LookDirection,
        dirty_chunks: &mut Vec<BlockPos>,
    ) {
        let Some(mut state) = place_block else {
            return;
        };
        let pos = hit.block_pos.relative(hit.face);
        if let Some(wall) = wall_torch(block_state_table.block_state_data(state).id()) {
            let directions = nearest_looking_directions(look, hit.face);
            let Some(placed) =
                torch_placement(block_state_table, chunks, pos, state, wall, directions)
            else {
                return;
            };
            state = placed;
        }

        // Only predict into an empty cell; replacing grass/water isn't handled
        // yet.
        if !block_state_table
            .block_state_data(chunks.get_block_state(pos.x, pos.y, pos.z))
            .is_air()
        {
            return;
        }

        // Don't predict a solid block overlapping the player; the server denies
        // it.
        if block_state_table.block_state_data(state).has_collision()
            && Aabb::block(pos.x, pos.y, pos.z).intersects(&player_aabb)
        {
            return;
        }

        self.retain_known_server_state(pos, BlockState::AIR, player_pos);
        chunks.set_block_state(pos.x, pos.y, pos.z, state, block_state_table);
        mark_dirty(&pos, dirty_chunks);
        // `BlockItem.place`, which the server sends only to other players.
        // TODO: placements this can't predict (multi-state blocks, items
        // named apart from their block, replaceable cells) play no place
        // sound until each block's `getStateForPlacement` is ported.
        let sounds = block_sounds_for_id(
            block_state_table,
            block_state_table.block_state_data(state).id(),
        );
        play_placed_or_broken(audio, &sounds.place_event, sounds, pos);
    }

    #[allow(clippy::too_many_arguments)]
    fn start_destroy_block(
        &mut self,
        block_registry: &BlockRegistry,
        hit: BlockHitResult,
        chunks: &ChunkStore,
        sender: &PacketSender,
        audio: &AudioEngine,
        player_pos: DVec3,
        on_ground: bool,
        creative: bool,
        held_stack: Option<&ItemStackData>,
        attributes: &AttributeMap,
        mob_effects: &ActiveMobEffects,
        eyes_in_water: bool,
        legacy_mining: LegacyMiningEnchantments,
        effects: &mut BreakEffects,
        dirty_chunks: &mut Vec<BlockPos>,
    ) {
        if !self.world_border.contains_block(hit.block_pos) {
            return;
        }
        let state = chunks.get_block_state(hit.block_pos.x, hit.block_pos.y, hit.block_pos.z);

        let block_state_data = block_registry.block_state_data(state);
        if block_state_data.is_air() {
            return;
        }

        // Vanilla `Item.canDestroyBlock`.
        if creative
            && held_stack
                .and_then(|stack| stack_tool(stack, block_registry.protocol()))
                .is_some_and(|tool| !tool.can_destroy_blocks_in_creative)
        {
            self.seq += 1;
            send_action(
                sender,
                Action::StartDestroyBlock,
                hit.block_pos,
                hit.face,
                self.seq,
            );
            self.destroy_delay = DESTROY_COOLDOWN;
            return;
        }

        let progress = destroy_progress(
            block_registry,
            state,
            on_ground,
            creative,
            held_stack,
            attributes,
            mob_effects,
            eyes_in_water,
            legacy_mining,
        );

        if progress >= 1.0 {
            if self.is_destroying {
                send_action(
                    sender,
                    Action::AbortDestroyBlock,
                    self.destroy_pos,
                    Direction::Down,
                    0,
                );
                self.is_destroying = false;
            }
            self.seq += 1;
            let seq = self.seq;
            send_action(
                sender,
                Action::StartDestroyBlock,
                hit.block_pos,
                hit.face,
                seq,
            );
            self.predict_destroy(
                block_registry,
                hit.block_pos,
                state,
                player_pos,
                chunks,
                audio,
                effects,
                dirty_chunks,
            );
            if creative {
                self.destroy_delay = DESTROY_COOLDOWN;
            }
            return;
        }

        if self.is_destroying && self.same_destroy_target(hit.block_pos, held_stack) {
            return;
        }

        if self.is_destroying {
            send_action(
                sender,
                Action::AbortDestroyBlock,
                self.destroy_pos,
                hit.face,
                0,
            );
        }

        self.seq += 1;
        let seq = self.seq;
        send_action(
            sender,
            Action::StartDestroyBlock,
            hit.block_pos,
            hit.face,
            seq,
        );

        self.is_destroying = true;
        self.destroy_pos = hit.block_pos;
        self.destroying_item = held_stack.cloned();
        self.destroy_progress = 0.0;
        self.destroy_ticks = 0.0;
    }

    #[allow(clippy::too_many_arguments)]
    fn continue_destroy_block(
        &mut self,
        block_registry: &BlockRegistry,
        hit: BlockHitResult,
        chunks: &ChunkStore,
        sender: &PacketSender,
        audio: &AudioEngine,
        player_pos: DVec3,
        on_ground: bool,
        creative: bool,
        held_stack: Option<&ItemStackData>,
        attributes: &AttributeMap,
        mob_effects: &ActiveMobEffects,
        eyes_in_water: bool,
        legacy_mining: LegacyMiningEnchantments,
        effects: &mut BreakEffects,
        dirty_chunks: &mut Vec<BlockPos>,
    ) {
        if self.destroy_delay > 0 {
            self.destroy_delay -= 1;
            return;
        }

        if !self.same_destroy_target(hit.block_pos, held_stack) {
            self.start_destroy_block(
                block_registry,
                hit,
                chunks,
                sender,
                audio,
                player_pos,
                on_ground,
                creative,
                held_stack,
                attributes,
                mob_effects,
                eyes_in_water,
                legacy_mining,
                effects,
                dirty_chunks,
            );
            return;
        }

        let state = chunks.get_block_state(hit.block_pos.x, hit.block_pos.y, hit.block_pos.z);
        let block_state_data = block_registry.block_state_data(state);
        if block_state_data.is_air() {
            self.is_destroying = false;
            return;
        }

        self.destroy_progress += destroy_progress(
            block_registry,
            state,
            on_ground,
            creative,
            held_stack,
            attributes,
            mob_effects,
            eyes_in_water,
            legacy_mining,
        );
        if self.destroy_ticks % 4.0 == 0.0 {
            play_hit_sound(
                audio,
                block_registry.block_state_table(),
                block_state_data.id(),
                hit.block_pos,
            );
        }
        self.destroy_ticks += 1.0;

        if self.destroy_progress >= 1.0 {
            self.seq += 1;
            let seq = self.seq;
            send_action(
                sender,
                Action::StopDestroyBlock,
                hit.block_pos,
                hit.face,
                seq,
            );
            self.predict_destroy(
                block_registry,
                hit.block_pos,
                state,
                player_pos,
                chunks,
                audio,
                effects,
                dirty_chunks,
            );
            self.destroy_delay = DESTROY_COOLDOWN;
            self.is_destroying = false;
            self.destroy_progress = 0.0;
            self.destroy_ticks = 0.0;
        }
    }

    /// Ports vanilla `MultiPlayerGameMode.ensureHasSentCarriedItem`: tell the
    /// server which hotbar slot is selected whenever it changes, so it resolves
    /// interactions against the item we're actually holding.
    pub fn ensure_has_sent_carried_item(&mut self, sender: &PacketSender, selected_slot: u8) {
        if selected_slot != self.carried_slot {
            self.carried_slot = selected_slot;
            sender.send(GamePacket::SetCarriedItem {
                slot: i16::from(selected_slot),
            });
        }
    }

    /// Vanilla `MultiPlayerGameMode.sameDestroyTarget`: still mining the same
    /// block with the same item.
    fn same_destroy_target(&self, pos: BlockPos, held: Option<&ItemStackData>) -> bool {
        self.destroy_pos == pos && same_item_same_components(held, self.destroying_item.as_ref())
    }

    pub fn stop_destroying_for_screen(&mut self, sender: &PacketSender) {
        self.miss_time = 0;
        self.stop_destroying(sender);
    }

    fn stop_destroying(&mut self, sender: &PacketSender) {
        if self.is_destroying {
            send_action(
                sender,
                Action::AbortDestroyBlock,
                self.destroy_pos,
                Direction::Down,
                0,
            );
            self.is_destroying = false;
            self.destroy_progress = 0.0;
            // Vanilla `MultiPlayerGameMode.stopDestroyBlock`.
            self.reset_attack_strength_ticker();
        }
    }
}

fn player_attribute(attributes: &AttributeMap, attribute: AttributeKind) -> f64 {
    attributes
        .value(attribute)
        .or_else(|| attribute.player_base_value())
        .unwrap_or(attribute.definition().default_value)
}

fn interaction_ranges(attributes: &AttributeMap, creative: bool, protocol: i32) -> (f64, f64) {
    if protocol <= 765 {
        // Fixed block/entity pick ranges before the 1.20.5 range attributes.
        if creative { (5.0, 6.0) } else { (4.5, 3.0) }
    } else {
        (
            player_attribute(attributes, AttributeKind::BlockInteractionRange),
            player_attribute(attributes, AttributeKind::EntityInteractionRange),
        )
    }
}

/// Vanilla `Player.isWithinBlockInteractionRange`.
pub fn within_block_interaction_range(
    eye: DVec3,
    pos: crate::position::BlockPos,
    attributes: &AttributeMap,
    creative: bool,
    protocol: i32,
    buffer: f64,
) -> bool {
    let range = interaction_ranges(attributes, creative, protocol).0 + buffer;
    let corner = pos.corner();
    eye.clamp(corner, corner + 1.0).distance_squared(eye) < range * range
}

/// Vanilla `Player.getCurrentItemAttackStrengthDelay`, in ticks. Equipment
/// and enchantment modifiers are applied server-side and arrive in the synced
/// `ATTACK_SPEED` attribute snapshot.
pub fn attack_strength_delay(attributes: &AttributeMap) -> f32 {
    let speed = player_attribute(attributes, AttributeKind::AttackSpeed);
    if speed <= 0.0 {
        f32::INFINITY
    } else {
        (1.0 / speed * 20.0) as f32
    }
}

/// Vanilla `ItemStack.isSameItemSameComponents`: item type and components,
/// never the count. `None` is the empty hand.
fn same_item_same_components(a: Option<&ItemStackData>, b: Option<&ItemStackData>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.is_same_item_and_components(b),
        _ => false,
    }
}

/// Vanilla `Item.use` past the consumable and bundle cases: the component
/// uses, then the `Item` subclasses whose use always succeeds.
// TODO: the conditional subclass uses (buckets, bottles, eyes of ender, gliding
// fireworks, items on a stick) and the failures of bows, crossbows, tridents
// and knowledge books.
fn item_use_result(stack: &ItemStackData, worn: Worn) -> UseResult {
    if let Some(equippable) = swappable(stack) {
        return equip_swap_result(&equippable, stack, worn);
    }
    if stack.component::<BlocksAttacks>().is_some() || stack.component::<KineticWeapon>().is_some()
    {
        return UseResult::Success { swing: false };
    }
    match item_resource_name(stack.kind).as_str() {
        "snowball" | "egg" | "blue_egg" | "brown_egg" | "ender_pearl" | "experience_bottle"
        | "splash_potion" | "lingering_potion" | "wind_charge" | "fishing_rod"
        | "writable_book" | "written_book" | "map" | "knowledge_book" => {
            UseResult::Success { swing: true }
        }
        "crossbow" | "trident" | "spyglass" | "goat_horn" => UseResult::Success { swing: false },
        _ => UseResult::Pass,
    }
}

/// The stack's `equippable`, if it swaps into its slot on use.
fn swappable(stack: &ItemStackData) -> Option<Equippable> {
    stack.component::<Equippable>().filter(|e| e.swappable)
}

/// Vanilla `Equippable.canBeEquippedBy`.
// TODO: a tag is read as the game's data pack has it, not as the server
// synced it, and one the data pack lacks is taken to include the entity.
pub(crate) fn can_be_equipped_by(equippable: &Equippable, kind: EntityKind) -> bool {
    match &equippable.allowed_entities {
        None => true,
        Some(HolderSet::Direct { contents }) => contents.contains(&kind),
        Some(HolderSet::Named { key, .. }) => Some(key)
            .filter(|key| key.namespace() == pomme_registry::identifier::DEFAULT_NAMESPACE)
            .and_then(|key| pomme_registry::tags::entities::named(key.path()))
            .is_none_or(|tag| tag.contains(&kind)),
    }
}

pub(crate) fn player_can_equip(equippable: &Equippable) -> bool {
    can_be_equipped_by(equippable, EntityKind::Player)
}

/// Vanilla `Equippable.swapWithEquipmentSlot` for a player, whose
/// `canUseSlot` is always true.
fn equip_swap_result(equippable: &Equippable, stack: &ItemStackData, worn: Worn) -> UseResult {
    if !player_can_equip(equippable) {
        return UseResult::Pass;
    }
    if worn.locked
        || worn
            .stack
            .is_some_and(|w| w.is_same_item_and_components(stack))
    {
        return UseResult::Fail;
    }
    UseResult::Success { swing: true }
}

/// Vanilla `showAsInteractableInSpectatorMode`: the block has a menu
/// provider (`getMenuProvider`) or is a portal.
pub(crate) fn interactable_in_spectator(block_state_data: &BlockStateData) -> bool {
    match block_state_data.id() {
        "lectern" => lectern_has_book(block_state_data),
        "nether_portal" | "end_portal" | "end_gateway" => true,
        id => has_menu_provider(id),
    }
}

fn lectern_has_book(lectern: &BlockStateData) -> bool {
    lectern.properties().get("has_book") == Some("true")
}

/// Vanilla `LecternBlock.useItemOn`, then `useWithoutItem` for the main
/// hand: one with a book opens; an empty one takes a lectern book (the
/// server places it), passes an empty hand on and consumes any other click
/// unswung. `None` leaves the click to the item.
fn lectern_use(
    lectern: &BlockStateData,
    hand: InteractionHand,
    held: Option<&ItemStackData>,
    item_tags: &ItemTags,
) -> Option<UseResult> {
    let main_hand = hand == InteractionHand::MainHand;
    if lectern_has_book(lectern) {
        return main_hand.then_some(UseResult::Success { swing: true });
    }
    let held = held?;
    if item_tags.is_tagged("lectern_books", held.kind) {
        return Some(UseResult::Success { swing: true });
    }
    main_hand.then_some(UseResult::Success { swing: false })
}

/// The blocks with a `getMenuProvider` whatever their state: every one but
/// the lectern.
fn has_menu_provider(id: &str) -> bool {
    matches!(
        id,
        "chest"
            | "trapped_chest"
            | "barrel"
            | "furnace"
            | "blast_furnace"
            | "smoker"
            | "hopper"
            | "dispenser"
            | "dropper"
            | "brewing_stand"
            | "beacon"
            | "crafter"
            | "crafting_table"
            | "anvil"
            | "chipped_anvil"
            | "damaged_anvil"
            | "cartography_table"
            | "enchanting_table"
            | "grindstone"
            | "loom"
            | "smithing_table"
            | "stonecutter"
    ) || id.ends_with("shulker_box")
        || id.ends_with("copper_chest")
}

/// Vanilla `BlockTransformer.playerHasBlockingItemUseIntent`: a main-hand
/// use with something that blocks attacks in the off hand, unsneaking,
/// leaves the block alone for the shield.
fn blocking_intent(
    hand: InteractionHand,
    off_hand: Option<&ItemStackData>,
    sneaking: bool,
) -> bool {
    hand == InteractionHand::MainHand
        && !sneaking
        && off_hand.is_some_and(|stack| stack.component::<BlocksAttacks>().is_some())
}

/// Whether `stack`'s `block_transformer` component holds the hoes' entry.
// TODO: the client doesn't keep the `block_transformer` registry (its
// elements are lists, which the registry holder leaves out), so the hoe's
// entry is told by the hoes' own default bytes and its transforms are
// `BlockTransformers.HOE`'s; a data pack's transformers, and the axe's and
// shovel's, aren't read.
fn transforms_as_hoe(stack: &ItemStackData) -> bool {
    let kind = DataComponentKind::BlockTransformer;
    let hoe = pomme_item::defaults::get(ItemKind::WoodenHoe, kind);
    hoe.is_some() && stack.component_bytes(kind) == hoe
}

/// `BlockTransformers.HOE` on the block `target` at `pos` clicked on `face`:
/// the block it turns into. Neither result changes in
/// `Block.updateFromNeighbourShapes`, and the rooted dirt's loot is the
/// server's.
fn hoe_transform(
    world: &PlaceWorld,
    pos: BlockPos,
    face: Direction,
    target: &str,
) -> Option<&'static str> {
    let tags = world.block_tags;
    let air_above = tags.contains("minecraft:air", world.block_id(pos.relative(Direction::Up)));
    if face != Direction::Down && air_above {
        if tags.contains("minecraft:turns_into_farmland", target) {
            return Some("farmland");
        }
        if target == "coarse_dirt" {
            return Some("dirt");
        }
    }
    (target == "rooted_dirt").then_some("dirt")
}

/// Vanilla `BlockSetType.canOpenByHand` for a door or trapdoor: every
/// type but iron's (gold has no door).
fn opens_by_hand(id: &str) -> bool {
    (id.ends_with("_door") || id.ends_with("_trapdoor")) && !id.starts_with("iron_")
}

/// `BlockSetType.doorOpen`, `doorClose`, `trapdoorOpen` and `trapdoorClose`
/// of the door or trapdoor `id`.
fn open_close_sound(id: &str, opening: bool) -> String {
    let family = if id.starts_with("cherry_") {
        "cherry_wood"
    } else if id.starts_with("crimson_") || id.starts_with("warped_") {
        "nether_wood"
    } else if id.starts_with("bamboo_") {
        "bamboo_wood"
    } else if id.contains("copper") {
        "copper"
    } else {
        "wooden"
    };
    let part = if id.ends_with("_trapdoor") {
        "trapdoor"
    } else {
        "door"
    };
    let action = if opening { "open" } else { "close" };
    format!("block.{family}_{part}.{action}")
}

/// Whether the block's `useWithoutItem` returns `SUCCESS` on the client
/// whatever its state, ending the click swung: no placement, no item use.
/// A menu block's does whether pomme shows the menu or not.
fn use_succeeds(id: &str) -> bool {
    id == "ender_chest" || has_menu_provider(id)
}

/// Vanilla `BlockBehaviour.getDestroyProgress` with `Player.getDestroySpeed`
/// as the numerator: the held tool's mining speed over hardness, divided by 30
/// with the correct tool for drops and 100 without.
#[allow(clippy::too_many_arguments)]
fn destroy_progress(
    block_registry: &BlockRegistry,
    state: BlockState,
    on_ground: bool,
    creative: bool,
    held_stack: Option<&ItemStackData>,
    attributes: &AttributeMap,
    mob_effects: &ActiveMobEffects,
    eyes_in_water: bool,
    legacy_mining: LegacyMiningEnchantments,
) -> f32 {
    if creative {
        return 1.0;
    }
    let block_state_data = block_registry.block_state_data(state);
    let block_data = block_registry.block(state).block_data();
    let tags = block_registry.tags();
    let protocol = block_registry.protocol();
    let block_name = block_state_data.id();
    if held_stack
        .is_some_and(|stack| sword_instantly_mines_legacy(stack.kind, block_name, protocol))
    {
        return 1.0;
    }
    let hardness = block_data.destroy_time;

    if hardness < 0.0 {
        return 0.0;
    }
    if hardness == 0.0 {
        return 1.0;
    }

    let tool = held_stack.and_then(|stack| stack_tool(stack, protocol));
    let speed = destroy_speed(
        tool.as_deref()
            .map_or(1.0, |tool| tool.mining_speed(block_name, tags)),
        on_ground,
        attributes,
        mob_effects,
        eyes_in_water,
        protocol,
        legacy_mining,
    );

    let correct_tool = !block_data.requires_correct_tool_for_drops
        || tool
            .as_deref()
            .is_some_and(|tool| tool.correct_for_drops(block_name, tags, protocol));
    let divisor = if correct_tool { 30.0 } else { 100.0 };
    speed / hardness / divisor
}

/// Vanilla 26.2 `Player.getDestroySpeed` modifier chain after the held
/// `Tool` component has supplied its base speed for the targeted block.
fn destroy_speed(
    mut speed: f32,
    on_ground: bool,
    attributes: &AttributeMap,
    mob_effects: &ActiveMobEffects,
    eyes_in_water: bool,
    protocol: i32,
    legacy_mining: LegacyMiningEnchantments,
) -> f32 {
    if speed > 1.0 {
        if protocol <= 766 {
            if legacy_mining.efficiency > 0 {
                speed += (legacy_mining.efficiency * legacy_mining.efficiency + 1) as f32;
            }
        } else {
            speed += player_attribute(attributes, AttributeKind::MiningEfficiency) as f32;
        }
    }

    if let Some(amplifier) = mob_effects.dig_speed_amplifier() {
        speed *= 1.0 + (amplifier + 1) as f32 * 0.2;
    }

    if let Some(amplifier) = mob_effects.amplifier(MINING_FATIGUE) {
        speed *= match amplifier {
            0 => 0.3,
            1 => 0.09,
            2 => 0.0027,
            _ => 0.00081,
        };
    }

    if protocol >= 766 {
        speed *= player_attribute(attributes, AttributeKind::BlockBreakSpeed) as f32;
    }
    if eyes_in_water {
        if protocol <= 766 {
            if !legacy_mining.aqua_affinity {
                speed /= 5.0;
            }
        } else {
            speed *= player_attribute(attributes, AttributeKind::SubmergedMiningSpeed) as f32;
        }
    }
    if !on_ground {
        speed /= 5.0;
    }
    speed
}

/// Plays a block's mining hit sound, matching vanilla
/// `MultiPlayerGameMode.continueDestroyBlock`: volume `(volume + 1) / 8`, pitch
/// `pitch * 0.5`.
fn play_hit_sound(audio: &AudioEngine, table: BlockStateTable, id: &str, pos: BlockPos) {
    let s = block_sounds_for_id(table, id);
    play_block_sound(
        audio,
        &s.hit_event,
        pos,
        (s.volume + 1.0) / 8.0,
        s.pitch * 0.5,
    );
}

/// Plays a block's break sound, matching vanilla `LevelEventHandler` event
/// 2001.
pub(crate) fn play_break_sound_for_id(
    audio: &AudioEngine,
    table: BlockStateTable,
    id: &str,
    pos: BlockPos,
) {
    let sounds = block_sounds_for_id(table, id);
    play_placed_or_broken(audio, &sounds.break_event, sounds, pos);
}

/// Vanilla `LevelEventHandler` event 1009: a block's fire put out (`data` 0),
/// or a burning entity's frost, which only older servers send (`data` 1).
pub(crate) fn play_fire_extinguish_sound(audio: &AudioEngine, pos: BlockPos, data: u32) {
    let (event, volume, pitch, spread) = match data {
        0 => ("block.fire.extinguish", 0.5, 2.6, 0.8),
        1 => ("entity.generic.extinguish_fire", 0.7, 1.6, 0.4),
        _ => return,
    };
    let pitch = pitch + (fastrand::f32() - fastrand::f32()) * spread;
    play_block_sound(audio, event, pos, volume, pitch);
}

/// A block's place or break `event`, which vanilla plays at volume
/// `(volume + 1) / 2` and pitch `pitch * 0.8`.
fn play_placed_or_broken(audio: &AudioEngine, event: &str, sounds: &BlockSounds, pos: BlockPos) {
    play_block_sound(
        audio,
        event,
        pos,
        (sounds.volume + 1.0) / 2.0,
        sounds.pitch * 0.8,
    );
}

/// Vanilla `ItemInHandRenderer.evaluateWhichHandsToRender` and
/// `selectionUsingItemWhileHoldingBowLike`, plus `submitArmWithItem`'s
/// `isScoping` early return, which hides both hands. `using` is the used hand
/// and item while an item use is active.
fn hand_render_selection(
    main: Option<&ItemStackData>,
    off: Option<&ItemStackData>,
    using: Option<(InteractionHand, ItemKind)>,
) -> HandRenderSelection {
    if using.is_some_and(|(_, kind)| kind == ItemKind::Spyglass) {
        return HandRenderSelection::NONE;
    }
    let holds = |kind| [main, off].iter().flatten().any(|s| s.kind == kind);
    if !holds(ItemKind::Bow) && !holds(ItemKind::Crossbow) {
        return HandRenderSelection::BOTH;
    }
    if let Some((hand, kind)) = using {
        if matches!(kind, ItemKind::Bow | ItemKind::Crossbow) {
            return match hand {
                InteractionHand::MainHand => HandRenderSelection::MAIN_ONLY,
                InteractionHand::OffHand => HandRenderSelection::OFF_ONLY,
            };
        }
        return if hand == InteractionHand::MainHand && off.is_some_and(is_charged_crossbow) {
            HandRenderSelection::MAIN_ONLY
        } else {
            HandRenderSelection::BOTH
        };
    }
    if main.is_some_and(is_charged_crossbow) {
        return HandRenderSelection::MAIN_ONLY;
    }
    HandRenderSelection::BOTH
}

/// Vanilla `ItemInHandRenderer.isChargedCrossbow` / `CrossbowItem.isCharged`.
pub(crate) fn is_charged_crossbow(stack: &ItemStackData) -> bool {
    stack.kind == ItemKind::Crossbow
        && stack
            .component::<ChargedProjectiles>()
            .is_some_and(|c| !c.items.is_empty())
}

/// Vanilla `Consumable.emitParticlesAndSounds`: the shared bite / final-gulp
/// burst of item crumbs plus the consume sound. The sound plays locally here
/// and again from the server's broadcast, doubling up for the eater exactly
/// like vanilla (MC-98310).
fn attack_animation(stack: Option<&ItemStackData>) -> SwingAnimation {
    stack
        .and_then(|stack| stack.component::<AttackAnimation>())
        .unwrap_or_default()
        .0
}

fn emit_consume_effects(
    consume: &ConsumeEffects,
    particle_count: u32,
    audio: &AudioEngine,
    particles: &mut ParticleStore,
    player_pos: DVec3,
    eye_pos: DVec3,
    look: LookDirection,
) {
    if consume.has_particles {
        particles.add_item_use_particles(
            particle_count,
            &consume.texture,
            eye_pos,
            look.x_rot_deg(),
            look.y_rot_deg(),
        );
    }
    let (volume, pitch) = if consume.drink {
        (0.5, 0.9 + fastrand::f32() * 0.1)
    } else {
        (
            if fastrand::bool() { 0.5 } else { 1.0 },
            1.0 + 0.2 * (fastrand::f32() - fastrand::f32()),
        )
    };
    audio.play_world_sound(
        &consume.sound,
        CATEGORY_PLAYERS,
        Position::new(player_pos.x, player_pos.y, player_pos.z),
        volume,
        pitch,
        fastrand::u64(..),
    );
}

/// A sound of the local player's own, at its feet.
fn play_self_sound(audio: &AudioEngine, event: &str, volume: f32, player_pos: DVec3) {
    audio.play_world_sound(
        &SoundRef::from_id(event),
        CATEGORY_PLAYERS,
        Position::new(player_pos.x, player_pos.y, player_pos.z),
        volume,
        1.0,
        fastrand::u64(..),
    );
}

/// Plays a block sound event at the block centre in the BLOCKS category with a
/// random variant. No-op for an empty event (a silent `SoundType` slot).
fn play_block_sound(audio: &AudioEngine, event: &str, pos: BlockPos, volume: f32, pitch: f32) {
    if event.is_empty() {
        return;
    }
    audio.play_world_sound(
        &SoundRef::event(event),
        CATEGORY_BLOCKS,
        Position::new(pos.x as f64 + 0.5, pos.y as f64 + 0.5, pos.z as f64 + 0.5),
        volume,
        pitch,
        fastrand::u64(..),
    );
}

/// Record an edited block. The caller (`core::dirty_sections_for_block`)
/// expands it into the affected 16³ sections, including neighbour
/// sections/columns when the block is on a boundary.
fn mark_dirty(pos: &BlockPos, dirty: &mut Vec<BlockPos>) {
    if !dirty.contains(pos) {
        dirty.push(*pos);
    }
}

/// `held_item` is the main-hand item id, which some outlines depend on.
pub fn raycast(
    origin: DVec3,
    dir: Vec3,
    max_dist: f32,
    chunks: &ChunkStore,
    block_state_table: BlockStateTable,
    held_item: Option<&str>,
) -> Option<BlockHitResult> {
    let reach_end = origin + dir.as_dvec3() * max_dist as f64;
    crate::physics::collision::traverse_blocks(origin, reach_end, |block_pos| {
        let state = chunks.get_block_state(block_pos.x, block_pos.y, block_pos.z);
        let block_state_data = block_state_table.block_state_data(state);
        if block_state_data.is_air() {
            return None;
        }
        let outline = block_shape::outline_shape_holding_data(block_state_data, held_item);
        let shape_offset =
            block_state_data.outline_shape_position(block_pos.x, block_pos.y, block_pos.z);
        let (hit_point, face) = clip_shape(origin, reach_end, shape_offset, outline)?;
        Some(BlockHitResult {
            block_pos,
            face,
            hit_point,
        })
    })
}

/// Ports vanilla `ProjectileUtil.getEntityHitResult`: clips the ray against
/// each entity's bounding box and keeps the nearest hit. A box containing the
/// ray origin counts as distance zero, and the last such box wins; a box hit
/// after one of those replaces it, as vanilla's loop does. Vanilla walks the
/// entities in the order they entered their section; ascending id stands in
/// for that, so equally near entities don't resolve at random. An entity
/// riding with the player (`same_root_vehicle`) is hit only where the ray
/// started inside a box.
fn nearest_entity_hit(
    from: DVec3,
    to: DVec3,
    entities: &EntityStore,
    non_living: &crate::entity::non_living::NonLivingStore,
    is_spectator: &dyn Fn(&crate::entity::LivingEntity) -> bool,
    same_root_vehicle: &dyn Fn(i32) -> bool,
) -> Option<EntityHitResult> {
    // (id, box, position, `canBePickedFromInside`, is a dragon part).
    let living = entities
        .living
        .iter()
        // `Player.isPickable`: never a spectator.
        .filter(|(_, entity)| entity.is_pickable() && !is_spectator(entity))
        .map(|(&entity_id, entity)| {
            let entity_pos: DVec3 = entity.position.into();
            // `SulfurCube.canBePickedFromInside`: not around its block.
            let swallowed = entity.entity_type == EntityKind::SulfurCube
                && entity.equipment(EquipmentSlot::Body).is_some();
            (
                entity_id,
                living_entity_aabb(entity),
                entity_pos,
                !swallowed,
                false,
            )
        });
    let dragon_parts = entities
        .dragon_parts()
        .map(|(entity_id, entity_pos, aabb)| (entity_id, aabb, entity_pos, true, true));
    let non_living = non_living
        .entities()
        .filter(|(_, entity)| entity.is_pickable())
        .filter_map(|(entity_id, entity)| {
            Some((entity_id, entity.pick_box()?, *entity.position, true, false))
        });
    let mut touched: Vec<_> = living
        .chain(dragon_parts)
        .chain(non_living)
        .filter_map(|(entity_id, aabb, entity_pos, from_inside, part)| {
            let (location, dist_sq) = if aabb.contains(from) {
                if !from_inside {
                    return None;
                }
                (from, 0.0)
            } else {
                let clip = aabb.clip(from, to)?;
                (clip, clip.distance_squared(from))
            };
            let hit = EntityHitResult {
                entity_id,
                location,
                entity_pos,
            };
            Some((hit, dist_sq, part))
        })
        .collect();
    // `Level.getEntities` lists dragon parts after the section entities.
    touched.sort_unstable_by_key(|(hit, _, part)| (*part, hit.entity_id));

    let mut nearest_dist_sq = f64::MAX;
    let mut nearest = None;
    for (hit, dist_sq, _) in touched {
        if dist_sq != 0.0 && dist_sq >= nearest_dist_sq && nearest_dist_sq != 0.0 {
            continue;
        }
        if dist_sq != 0.0 && same_root_vehicle(hit.entity_id) {
            if nearest_dist_sq == 0.0 {
                nearest = Some(hit);
            }
            continue;
        }
        nearest_dist_sq = dist_sq;
        nearest = Some(hit);
    }
    nearest
}

/// How far along the ray vanilla `VoxelShape.clip` probes to decide whether it
/// started inside the shape.
const INSIDE_PROBE_FRACTION: f64 = 0.001;

/// Ports vanilla `VoxelShape.clip`: a ray starting inside the shape hits it at
/// the probe point, otherwise the nearest box entry wins. An empty shape, or
/// a ray too short to have a direction, is never hit, so the caller walks on
/// to the next block.
pub(crate) fn clip_shape(
    from: DVec3,
    to: DVec3,
    offset: DVec3,
    boxes: &[LocalBox],
) -> Option<(DVec3, Direction)> {
    let ray = to - from;
    if boxes.is_empty() || ray.length_squared() < 1.0e-7 {
        return None;
    }
    let probe = from + ray * INSIDE_PROBE_FRACTION;

    let starts_inside = boxes
        .iter()
        .any(|&b| Aabb::from_local(b, offset).contains(probe));
    if starts_inside {
        return Some((probe, Direction::approximate_nearest(ray).opposite()));
    }

    let (t, face) = aabb::clip_boxes(boxes, offset, from, to)?;
    Some((from + ray * t, face_direction(face)))
}

/// Vanilla `AABB.getDirection`: a ray entering a box's min face on an axis is
/// travelling positive along it, so the face it hit points back the other way.
fn face_direction(face: Face) -> Direction {
    match (face.axis, face.max) {
        (Axis::X, false) => Direction::West,
        (Axis::X, true) => Direction::East,
        (Axis::Y, false) => Direction::Down,
        (Axis::Y, true) => Direction::Up,
        (Axis::Z, false) => Direction::North,
        (Axis::Z, true) => Direction::South,
    }
}

fn send_action(
    sender: &PacketSender,
    action: Action,
    pos: BlockPos,
    direction: Direction,
    seq: u32,
) {
    sender.send(GamePacket::PlayerAction {
        action,
        pos: pos.into(),
        direction: direction.into(),
        sequence: seq as i32,
    });
}

/// A swing from using an item, block or entity, which 26.3 leaves to the
/// server: it swings on handling the use. An older server is told.
pub(crate) fn send_use_swing(sender: &PacketSender, hand: InteractionHand) {
    sender.use_swing(hand);
}

/// Q / Ctrl+Q, vanilla `LocalPlayer.drop`'s player-action packet.
pub(crate) fn send_drop(sender: &PacketSender, whole_stack: bool) {
    let action = if whole_stack {
        Action::DropAllItems
    } else {
        Action::DropItem
    };
    send_action(sender, action, BlockPos::default(), Direction::Down, 0);
}

/// F, vanilla `Minecraft.handleKeybinds`' offhand swap.
pub(crate) fn send_swap_offhand(sender: &PacketSender) {
    send_action(
        sender,
        Action::SwapItemWithOffhand,
        BlockPos::default(),
        Direction::Down,
        0,
    );
}

/// The wall block of a single-state torch's `StandingAndWallBlockItem`.
fn wall_torch(standing: &str) -> Option<&'static str> {
    match standing {
        "torch" => Some("wall_torch"),
        "soul_torch" => Some("soul_wall_torch"),
        "copper_torch" => Some("copper_wall_torch"),
        _ => None,
    }
}

/// Vanilla `Direction.orderedByNearest`: the six directions, the one the
/// player looks most along first.
fn ordered_by_nearest(look: LookDirection) -> [Direction; 6] {
    use crate::physics::movement::{mth_cos, mth_sin};
    let pitch = look.x_rot_rad();
    let yaw = -look.y_rot_rad();
    let (pitch_sin, pitch_cos) = (mth_sin(pitch), mth_cos(pitch));
    let (yaw_sin, yaw_cos) = (mth_sin(yaw), mth_cos(yaw));
    let (x_pos, y_pos, z_pos) = (yaw_sin > 0.0, pitch_sin < 0.0, yaw_cos > 0.0);
    let x_yaw = if x_pos { yaw_sin } else { -yaw_sin };
    let y_mag = if y_pos { -pitch_sin } else { pitch_sin };
    let z_yaw = if z_pos { yaw_cos } else { -yaw_cos };
    let (x_mag, z_mag) = (x_yaw * pitch_cos, z_yaw * pitch_cos);
    let axis_x = if x_pos {
        Direction::East
    } else {
        Direction::West
    };
    let axis_y = if y_pos {
        Direction::Up
    } else {
        Direction::Down
    };
    let axis_z = if z_pos {
        Direction::South
    } else {
        Direction::North
    };
    let [a, b, c] = if x_yaw > z_yaw {
        if y_mag > x_mag {
            [axis_y, axis_x, axis_z]
        } else if z_mag > y_mag {
            [axis_x, axis_z, axis_y]
        } else {
            [axis_x, axis_y, axis_z]
        }
    } else if y_mag > z_mag {
        [axis_y, axis_z, axis_x]
    } else if x_mag > y_mag {
        [axis_z, axis_x, axis_y]
    } else {
        [axis_z, axis_y, axis_x]
    };
    [a, b, c, c.opposite(), b.opposite(), a.opposite()]
}

/// Vanilla `BlockPlaceContext.getNearestLookingDirections` for a click that
/// doesn't replace its block: toward the clicked face first.
fn nearest_looking_directions(look: LookDirection, clicked: Direction) -> [Direction; 6] {
    let mut directions = ordered_by_nearest(look);
    let first = directions
        .iter()
        .position(|&d| d == clicked.opposite())
        .unwrap_or(0);
    directions[..=first].rotate_right(1);
    directions
}

/// Vanilla `StandingAndWallBlockItem.getPlacementState` for a torch, with
/// `WallTorchBlock.getStateForPlacement` and both torches' `canSurvive`.
/// `None` skips the prediction: where vanilla places nothing, where the
/// table lacks face sturdiness, and where a standing torch would rest on a
/// block whose centre support (`canSupportCenter`) the tables don't record.
fn torch_placement(
    table: BlockStateTable,
    chunks: &ChunkStore,
    pos: BlockPos,
    standing: BlockState,
    wall: &str,
    directions: [Direction; 6],
) -> Option<BlockState> {
    let at = |p: BlockPos| table.block_state_data(chunks.get_block_state(p.x, p.y, p.z));
    let mut wall_state = None;
    for &direction in directions.iter().filter(|d| d.axis() != 1) {
        let facing = direction.opposite();
        if at(pos.relative(direction)).is_full_face_sturdy(facing)? {
            wall_state = table.state_with(wall, &[("facing", facing.name())]);
            break;
        }
    }
    for direction in directions {
        match direction {
            Direction::Up => {}
            Direction::Down => {
                let below = at(pos.relative(Direction::Down));
                if below.is_full_face_sturdy(Direction::Up)? {
                    return Some(standing);
                }
                if below.has_collision() {
                    return None;
                }
            }
            _ if wall_state.is_some() => return wall_state,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use crate::entity::non_living::NonLivingStore;
    #[test]
    fn every_menu_block_ends_the_use_click() {
        for id in [
            "stonecutter",
            "grindstone",
            "beacon",
            "loom",
            "cartography_table",
            "smithing_table",
            "enchanting_table",
            "ender_chest",
            "weathered_copper_chest",
            "red_shulker_box",
            "chipped_anvil",
        ] {
            assert!(super::use_succeeds(id), "{id}");
        }
        for id in ["stone", "lectern", "nether_portal", "red_bed"] {
            assert!(!super::use_succeeds(id), "{id}");
        }
    }

    use glam::dvec3;
    use pomme_protocol::version::NATIVE;

    use super::*;
    use crate::attribute::AttributeSnapshot;
    use crate::mob_effect::{CONDUIT_POWER, HASTE, MobEffectInstance};
    use crate::world::block::{BlockTags, block_tags_for_test};

    #[test]
    fn carried_slot_starts_at_vanilla_zero_and_only_sends_on_change() {
        use crate::net::sender::Outbound;

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let sender = PacketSender::new(tx);
        let mut state = InteractionState::new();

        state.ensure_has_sent_carried_item(&sender, 0);
        assert!(rx.try_recv().is_err());

        state.ensure_has_sent_carried_item(&sender, 5);
        let Outbound::Packet(packet) = rx.try_recv().expect("slot change packet") else {
            panic!("expected structured packet");
        };
        assert_eq!(*packet, GamePacket::SetCarriedItem { slot: 5 });
    }

    #[test]
    fn hand_render_selection_matches_vanilla() {
        use pomme_item::ItemStack;

        let stack = |kind| ItemStackData::new(kind, 1);
        let charged = ItemStack::new(ItemKind::Crossbow, 1)
            .with(&ChargedProjectiles {
                items: vec![ItemStack::new(ItemKind::Arrow, 1)],
            })
            .as_present()
            .cloned()
            .unwrap();
        let (stone, bow, crossbow, totem) = (
            stack(ItemKind::Stone),
            stack(ItemKind::Bow),
            stack(ItemKind::Crossbow),
            stack(ItemKind::TotemOfUndying),
        );
        let main = InteractionHand::MainHand;
        let off = InteractionHand::OffHand;
        let cases = [
            (&stone, &totem, None, HandRenderSelection::BOTH),
            (&charged, &totem, None, HandRenderSelection::MAIN_ONLY),
            (&crossbow, &totem, None, HandRenderSelection::BOTH),
            (&stone, &charged, None, HandRenderSelection::BOTH),
            (
                &stone,
                &charged,
                Some((main, ItemKind::Apple)),
                HandRenderSelection::MAIN_ONLY,
            ),
            (
                &stone,
                &bow,
                Some((off, ItemKind::Bow)),
                HandRenderSelection::OFF_ONLY,
            ),
            (
                &bow,
                &totem,
                Some((main, ItemKind::Bow)),
                HandRenderSelection::MAIN_ONLY,
            ),
            (
                &stack(ItemKind::Spyglass),
                &totem,
                Some((main, ItemKind::Spyglass)),
                HandRenderSelection::NONE,
            ),
        ];
        for (i, (main, off, using, expected)) in cases.into_iter().enumerate() {
            assert_eq!(
                hand_render_selection(Some(main), Some(off), using),
                expected,
                "case {i}"
            );
        }
    }

    fn eating_apple(hand: InteractionHand) -> ActiveUse {
        ActiveUse {
            hand,
            kind: ItemKind::Apple,
            anim: ItemUseAnimation::Eat,
            bundle: None,
            consume: Some(ConsumeEffects {
                sound: SoundRef::event("entity.generic.eat"),
                drink: false,
                has_particles: true,
                texture: "item/apple".to_string(),
            }),
            use_effects: UseEffects::default(),
            duration: 32,
            lowered_sound: None,
            riptide: 0.0,
            remaining: 12,
        }
    }

    #[test]
    fn iron_doors_do_not_open_by_hand() {
        assert!(opens_by_hand("oak_door"));
        assert!(opens_by_hand("copper_trapdoor"));
        assert!(opens_by_hand("waxed_exposed_copper_door"));
        assert!(!opens_by_hand("iron_door"));
        assert!(!opens_by_hand("iron_trapdoor"));
        assert!(!opens_by_hand("oak_fence_gate"));
    }

    #[test]
    fn a_door_toggles_both_halves_at_once() {
        let block_registry = BlockRegistry::native();
        let chunks = ChunkStore::with_origin_chunk();
        let table = block_registry.block_state_table();
        let half = |half| {
            table
                .state_with("oak_door", &[("half", half), ("open", "false")])
                .expect("door state")
        };
        let lower = BlockPos::new(1, 64, 1);
        chunks.set_block_state(1, 64, 1, half("lower"), table);
        chunks.set_block_state(1, 65, 1, half("upper"), table);
        let opened = table
            .with_property(half("lower"), "open", "true")
            .expect("open");
        InteractionState::new().predict_door_partner(
            table,
            lower,
            table.block_state_data(half("lower")),
            opened,
            &chunks,
            DVec3::ZERO,
            &mut Vec::new(),
        );
        let upper = table.block_state_data(chunks.get_block_state(1, 65, 1));
        assert_eq!(upper.properties().get("open"), Some("true"));
        assert_eq!(upper.properties().get("half"), Some("upper"));
    }

    #[test]
    fn doors_open_and_close_with_their_own_sounds() {
        let sound = open_close_sound;
        assert_eq!(sound("oak_door", true), "block.wooden_door.open");
        assert_eq!(
            sound("warped_trapdoor", false),
            "block.nether_wood_trapdoor.close"
        );
        assert_eq!(sound("cherry_door", true), "block.cherry_wood_door.open");
        assert_eq!(
            sound("bamboo_trapdoor", true),
            "block.bamboo_wood_trapdoor.open"
        );
        assert_eq!(sound("waxed_copper_door", false), "block.copper_door.close");
    }

    fn start_plain_swing(state: &mut InteractionState, hand: InteractionHand) {
        state.start_swing(
            hand,
            SwingAnimation::default(),
            &ActiveMobEffects::default(),
        );
    }

    #[test]
    fn a_server_swing_starts_the_players_swing() {
        let mut state = InteractionState::new();
        start_plain_swing(&mut state, InteractionHand::OffHand);
        state.swing.tick();
        state.swing.tick();
        assert!(state.arm_swinging());
        assert_eq!(state.swing_progress(InteractionHand::MainHand, 0.0), 0.0);
        assert!(state.swing_progress(InteractionHand::OffHand, 1.0) > 0.0);
    }

    #[test]
    fn only_the_swinging_arm_swings() {
        let mut state = InteractionState::new();
        start_plain_swing(&mut state, InteractionHand::OffHand);
        state.swing.tick();
        state.swing.tick();
        assert!(state.swing_progress(InteractionHand::OffHand, 1.0) > 0.0);
        assert_eq!(state.swing_progress(InteractionHand::MainHand, 1.0), 0.0);
    }

    #[test]
    fn an_item_on_cooldown_passes_before_its_use_on() {
        let mut state = InteractionState::new();
        state.item_cooldowns.set("minecraft:iron_hoe".into(), 20);
        let hoe = Some(ItemKind::IronHoe);
        let result = use_on_state(state, "grass_block", &[], hoe, Direction::Up).0;
        assert_eq!(result, UseResult::Pass);
    }

    #[test]
    fn respawning_clears_item_cooldowns() {
        let mut state = InteractionState::new();
        let shield = ItemStackData::new(ItemKind::Shield, 1);
        state.item_cooldowns.set("minecraft:shield".into(), 100);
        state.reset_player_transients_for_respawn();
        assert!(!state.item_cooldowns.is_on_cooldown(&shield));
    }

    #[test]
    fn a_raised_shield_blocks_in_its_hand() {
        let mut state = InteractionState::new();
        let shield = ItemStackData::new(ItemKind::Shield, 1);
        state.using_item = block_use(InteractionHand::OffHand, &shield);
        assert!(matches!(
            state.use_animation(
                InteractionHand::OffHand,
                0.0,
                None,
                &RegistryHolder::default()
            ),
            Some(UseAnim::Block)
        ));
        assert!(
            state
                .use_animation(
                    InteractionHand::MainHand,
                    0.0,
                    None,
                    &RegistryHolder::default()
                )
                .is_none()
        );
    }

    #[test]
    fn only_the_used_hand_animates() {
        let mut state = InteractionState::new();
        state.using_item = Some(eating_apple(InteractionHand::OffHand));
        assert!(
            state
                .use_animation(
                    InteractionHand::OffHand,
                    0.0,
                    None,
                    &RegistryHolder::default()
                )
                .is_some()
        );
        assert!(
            state
                .use_animation(
                    InteractionHand::MainHand,
                    0.0,
                    None,
                    &RegistryHolder::default()
                )
                .is_none()
        );
    }

    /// Vanilla `Item.use`: a plain item passes so the other hand gets a go;
    /// throwables swing, shields and bows start a use without one; armor
    /// fails when the same piece is worn or the worn one is bound.
    #[test]
    fn item_use_results_follow_item_use() {
        let result = |kind| item_use_result(&ItemStackData::new(kind, 1), Worn::default());
        assert_eq!(result(ItemKind::Stone), UseResult::Pass);
        assert_eq!(
            result(ItemKind::Snowball),
            UseResult::Success { swing: true }
        );
        assert_eq!(
            result(ItemKind::Shield),
            UseResult::Success { swing: false }
        );
        assert_eq!(
            result(ItemKind::DiamondHelmet),
            UseResult::Success { swing: true }
        );

        let helmet = ItemStackData::new(ItemKind::IronHelmet, 1);
        let worn = |stack, locked| Worn {
            stack: Some(stack),
            locked,
        };
        let other = ItemStackData::new(ItemKind::GoldenHelmet, 1);
        assert_eq!(
            item_use_result(&helmet, worn(&helmet, false)),
            UseResult::Fail
        );
        assert_eq!(
            item_use_result(&helmet, worn(&other, true)),
            UseResult::Fail
        );
        assert_eq!(
            item_use_result(&helmet, worn(&other, false)),
            UseResult::Success { swing: true }
        );
    }

    #[test]
    fn respawn_resets_player_owned_interaction_transients() {
        let mut state = InteractionState::new();
        start_plain_swing(&mut state, InteractionHand::MainHand);
        state.attack_strength_ticker = 7;
        state.last_item_in_main_hand = Some(ItemStackData::new(ItemKind::Stone, 1));
        state.using_item = Some(eating_apple(InteractionHand::MainHand));

        state.reset_player_transients_for_respawn();

        assert_eq!(state.swing_state().current(), None);
        assert_eq!(state.attack_strength_ticker, 0);
        assert!(state.last_item_in_main_hand.is_none());
        assert!(state.using_item.is_none());
    }

    #[test]
    fn a_shield_is_held_up_and_nothing_else_is() {
        let shield = ItemStackData::new(ItemKind::Shield, 1);
        let use_ = block_use(InteractionHand::OffHand, &shield).expect("a shield blocks");
        assert_eq!(use_.anim, ItemUseAnimation::Block);
        assert_eq!(
            (use_.duration, use_.hand),
            (HELD_USE_DURATION, InteractionHand::OffHand)
        );
        assert!(use_.consume.is_none());
        let apple = ItemStackData::new(ItemKind::Apple, 1);
        assert!(block_use(InteractionHand::MainHand, &apple).is_none());
    }

    #[test]
    fn a_bow_draws_given_ammo_or_creative() {
        let bow = ItemStackData::new(ItemKind::Bow, 1);
        assert!(bow_use(InteractionHand::MainHand, &bow, false, false).is_none());
        assert!(bow_use(InteractionHand::MainHand, &bow, true, false).is_some());
        let draw = bow_use(InteractionHand::OffHand, &bow, false, true).expect("ammo draws");
        assert_eq!(draw.anim, ItemUseAnimation::Bow);
        assert_eq!(
            (draw.duration, draw.hand),
            (HELD_USE_DURATION, InteractionHand::OffHand)
        );

        let mut state = InteractionState::new();
        assert_eq!(state.bow_draw_ticks(), None);
        state.using_item = Some(draw);
        assert_eq!(state.bow_draw_ticks(), Some(0));
        state.using_item.as_mut().unwrap().remaining -= 5;
        assert_eq!(state.bow_draw_ticks(), Some(5));
        state.using_item = Some(eating_apple(InteractionHand::MainHand));
        assert_eq!(state.bow_draw_ticks(), None);
    }

    #[test]
    fn synced_using_item_flag_clears_server_stopped_use() {
        let mut state = InteractionState::new();
        state.using_item = Some(eating_apple(InteractionHand::MainHand));

        state.sync_using_item_flag(true);
        assert!(state.using_item.is_some());
        state.sync_using_item_flag(false);
        assert!(state.using_item.is_none());
    }

    #[test]
    fn dead_player_heartbeat_stops_swing_on_removal_tick_but_not_attack_cooldown() {
        let mut state = InteractionState::new();
        start_plain_swing(&mut state, InteractionHand::MainHand);
        state.attack_strength_ticker = 0;

        state.tick_dead_player_state(None, true);
        state.tick_dead_player_state(None, true);
        let progress = state.swing_progress(InteractionHand::MainHand, 1.0);
        assert!(progress > 0.0);
        assert_eq!(state.attack_strength_ticker, 2);

        state.tick_dead_player_state(None, false);
        assert_eq!(
            state.swing_progress(InteractionHand::MainHand, 1.0),
            progress,
            "Player.aiStep must be skipped on the tick-20 removal tick"
        );
        assert_eq!(
            state.attack_strength_ticker, 3,
            "Player.tick state after super.tick still advances once on the removal tick"
        );
    }

    /// Vanilla `isSameItemSameComponents`: count never matters, the item type
    /// does, and the empty hand only matches itself.
    #[test]
    fn item_comparison_ignores_count() {
        let a = ItemStackData::new(ItemKind::Stone, 1);
        assert!(same_item_same_components(
            Some(&a),
            Some(&ItemStackData::new(ItemKind::Stone, 64))
        ));
        assert!(!same_item_same_components(
            Some(&a),
            Some(&ItemStackData::new(ItemKind::Dirt, 1))
        ));
        assert!(!same_item_same_components(Some(&a), None));
        assert!(same_item_same_components(None, None));
    }

    /// Torch placement at (1, 64, 1), with stone behind it to the north
    /// and `below` under it.
    fn place_torch(below: &str, clicked: Direction, look: LookDirection) -> Option<BlockState> {
        let table = BlockRegistry::native().block_state_table();
        let chunks = ChunkStore::with_origin_chunk();
        let state = |name| table.first_state_of(name).expect("state");
        chunks.set_block_state(1, 64, 0, state("stone"), table);
        chunks.set_block_state(1, 63, 1, state(below), table);
        let directions = nearest_looking_directions(look, clicked);
        torch_placement(
            table,
            &chunks,
            BlockPos::new(1, 64, 1),
            state("torch"),
            "wall_torch",
            directions,
        )
    }

    /// The wall torch on the stone `place_torch` puts to the north.
    fn south_wall_torch() -> Option<BlockState> {
        BlockRegistry::native()
            .block_state_table()
            .state_with("wall_torch", &[("facing", "south")])
    }

    #[test]
    fn directions_order_by_where_the_player_looks() {
        use Direction::*;
        assert_eq!(ordered_by_nearest(LookDirection::new(0.0, 0.0))[0], South);
        assert_eq!(
            ordered_by_nearest(LookDirection::new(180.0, 10.0))[0],
            North
        );
        assert_eq!(ordered_by_nearest(LookDirection::new(90.0, 0.0))[0], West);
        assert_eq!(ordered_by_nearest(LookDirection::new(0.0, 80.0))[0], Down);
        // The clicked face's opposite leads, the rest keep their order.
        let looking = nearest_looking_directions(LookDirection::new(0.0, 80.0), North);
        assert_eq!(looking[..2], [South, Down]);
    }

    #[test]
    fn a_torch_on_a_wall_predicts_the_wall_torch() {
        // Clicking the wall's south face, even looking down at the floor.
        for pitch in [10.0, 80.0] {
            let look = LookDirection::new(180.0, pitch);
            assert_eq!(
                place_torch("stone", Direction::South, look),
                south_wall_torch()
            );
        }
        // Clicking the floor stands it up.
        let down = LookDirection::new(180.0, 80.0);
        assert_eq!(
            place_torch("stone", Direction::Up, down),
            BlockRegistry::native()
                .block_state_table()
                .first_state_of("torch")
        );
    }

    #[test]
    fn a_torch_with_unknown_support_predicts_nothing() {
        let down = LookDirection::new(0.0, 80.0);
        // A fence top supports a torch's centre, which the tables don't say.
        assert_eq!(place_torch("oak_fence", Direction::Up, down), None);
    }

    #[test]
    fn a_torch_with_nothing_below_falls_back_to_the_wall() {
        let look = LookDirection::new(0.0, 80.0);
        assert_eq!(place_torch("air", Direction::Up, look), south_wall_torch());
    }

    /// A main-hand use of `held`, with nothing to place, on block `name`
    /// with `props` at (1, 64, 1): its result and the packets sent.
    fn use_on(
        name: &str,
        props: &[(&str, &str)],
        held: Option<ItemKind>,
    ) -> (
        UseResult,
        tokio::sync::mpsc::UnboundedReceiver<crate::net::sender::Outbound>,
    ) {
        use_on_face(name, props, held, Direction::Up)
    }

    fn use_on_face(
        name: &str,
        props: &[(&str, &str)],
        held: Option<ItemKind>,
        face: Direction,
    ) -> (
        UseResult,
        tokio::sync::mpsc::UnboundedReceiver<crate::net::sender::Outbound>,
    ) {
        use_on_state(InteractionState::new(), name, props, held, face)
    }

    /// As [`use_on_face`], by `state`.
    fn use_on_state(
        mut state: InteractionState,
        name: &str,
        props: &[(&str, &str)],
        held: Option<ItemKind>,
        face: Direction,
    ) -> (
        UseResult,
        tokio::sync::mpsc::UnboundedReceiver<crate::net::sender::Outbound>,
    ) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let block_registry = BlockRegistry::native();
        let chunks = ChunkStore::with_origin_chunk();
        let table = block_registry.block_state_table();
        let block = table.state_with(name, props).expect("block state");
        chunks.set_block_state(1, 64, 1, block, table);
        let hit = BlockHitResult {
            block_pos: BlockPos::new(1, 64, 1),
            face,
            hit_point: dvec3(1.5, 64.5625, 1.5),
        };
        let entities = EntityStore::new();
        let non_living = NonLivingStore::new();
        let player_aabb = Aabb::new(dvec3(1.2, 64.0, -0.8), dvec3(1.8, 65.8, -0.2));
        let block_tags = place_tags(table);
        let world = PlaceWorld {
            chunks: &chunks,
            table,
            block_tags: &block_tags,
            entities: &entities,
            non_living: &non_living,
            is_spectator: &|_| false,
            spectator: false,
            player_aabb,
        };
        let result = state.use_item_on(
            &block_registry,
            &PacketSender::new(tx),
            &AudioEngine::silent(),
            &world,
            hit,
            InteractionHand::MainHand,
            None,
            held.map(|kind| ItemStackData::new(kind, 1)).as_ref(),
            &ItemTags::default(),
            false,
            false,
            dvec3(1.5, 64.0, -0.5),
            player_aabb,
            LookDirection::new(0.0, 0.0),
            &mut Vec::new(),
        );
        (result, rx)
    }

    #[test]
    fn a_minecart_needs_a_rail() {
        let swung = UseResult::Success { swing: true };
        let on = |name| use_on(name, &[], Some(ItemKind::Minecart)).0;
        assert_eq!(on("rail"), swung);
        assert_eq!(on("activator_rail"), swung);
        assert_eq!(on("stone"), UseResult::Fail);
    }

    #[test]
    fn an_item_frame_hangs_on_any_solid_face() {
        let on = |name, face| use_on_face(name, &[], Some(ItemKind::ItemFrame), face).0;
        let (hung, dropped) = (
            UseResult::Success { swing: true },
            UseResult::Success { swing: false },
        );
        for face in [Direction::South, Direction::Up, Direction::Down] {
            assert_eq!(on("stone", face), hung);
        }
        assert_eq!(on("torch", Direction::South), dropped);
        assert_eq!(on("repeater", Direction::South), hung);
        assert_eq!(on("repeater", Direction::Up), dropped);
    }

    #[test]
    fn a_hoe_tills_what_its_block_transformer_takes() {
        let swung = UseResult::Success { swing: true };
        let hoe = |name, face| use_on_face(name, &[], Some(ItemKind::IronHoe), face).0;
        assert_eq!(hoe("grass_block", Direction::Up), swung);
        assert_eq!(hoe("coarse_dirt", Direction::North), swung);
        assert_eq!(hoe("grass_block", Direction::Down), UseResult::Pass);
        assert_eq!(hoe("rooted_dirt", Direction::Down), swung);
        assert_eq!(hoe("stone", Direction::Up), UseResult::Pass);
        let stick = use_on("grass_block", &[], Some(ItemKind::Stick)).0;
        assert_eq!(stick, UseResult::Pass);
    }

    #[test]
    fn a_shield_in_the_off_hand_keeps_the_main_hand_from_transforming() {
        let shield = ItemStackData::new(ItemKind::Shield, 1);
        let main = InteractionHand::MainHand;
        assert!(blocking_intent(main, Some(&shield), false));
        assert!(!blocking_intent(main, Some(&shield), true));
        assert!(!blocking_intent(
            InteractionHand::OffHand,
            Some(&shield),
            false
        ));
        let stick = ItemStackData::new(ItemKind::Stick, 1);
        assert!(!blocking_intent(main, Some(&stick), false));
    }

    #[test]
    fn a_spawn_egg_swings_on_a_block() {
        let result = use_on("stone", &[], Some(ItemKind::PigSpawnEgg)).0;
        assert_eq!(result, UseResult::Success { swing: true });
    }

    /// The server's tags the item placements read.
    fn place_tags(table: BlockStateTable) -> crate::world::block::BlockTags {
        crate::world::block::block_tags_for_test(
            table,
            &[
                (
                    "rails",
                    &["rail", "powered_rail", "detector_rail", "activator_rail"],
                ),
                ("turns_into_farmland", &["grass_block", "dirt_path", "dirt"]),
                ("air", &["air", "void_air", "cave_air"]),
            ],
        )
    }

    /// A boat aimed down at (1, 64, 1), which holds `name`.
    fn boat_over(name: &str) -> UseResult {
        boat_over_with(name, None)
    }

    /// As [`boat_over`], with a living `kind` standing at the boat's spot.
    fn boat_over_with(name: &str, kind: Option<EntityKind>) -> UseResult {
        let mut entities = EntityStore::new();
        if let Some(kind) = kind {
            let mut entity = crate::entity::LivingEntity::new(
                kind,
                Position::new(1.5, 65.0, 1.5),
                LookDirection::default(),
                uuid::Uuid::nil(),
            );
            entity.health = 10.0;
            entities.living.insert(1, entity);
        }
        boat_over_in(name, &entities, &NonLivingStore::new())
    }

    /// As [`boat_over`], among `entities` and `non_living`.
    fn boat_over_in(name: &str, entities: &EntityStore, non_living: &NonLivingStore) -> UseResult {
        place_world(name, entities, non_living, |world| {
            let mut state = InteractionState::new();
            state.block_range = 4.5;
            state.boat_use(
                world,
                &ItemStackData::new(ItemKind::OakBoat, 1),
                dvec3(1.5, 66.0, 1.5),
                dvec3(0.0, -1.0, 0.0),
            )
        })
    }

    /// Runs `f` in a world whose (1, 64, 1) holds `name`, with the player
    /// out of the way.
    fn place_world<T>(
        name: &str,
        entities: &EntityStore,
        non_living: &NonLivingStore,
        f: impl FnOnce(&PlaceWorld) -> T,
    ) -> T {
        let chunks = ChunkStore::with_origin_chunk();
        let table = BlockRegistry::native().block_state_table();
        let state = table.state_with(name, &[]).expect("block state");
        chunks.set_block_state(1, 64, 1, state, table);
        let block_tags = place_tags(table);
        f(&PlaceWorld {
            chunks: &chunks,
            table,
            block_tags: &block_tags,
            entities,
            non_living,
            is_spectator: &|_| false,
            spectator: false,
            player_aabb: Aabb::new(dvec3(10.0, 64.0, 10.0), dvec3(10.6, 65.8, 10.6)),
        })
    }

    /// A store with a minecart over (1, 64, 1), its feet at `y`.
    fn cart_over_the_target(y: f64) -> NonLivingStore {
        let mut non_living = NonLivingStore::new();
        non_living.spawn(
            2,
            EntityKind::Minecart,
            uuid::Uuid::nil(),
            Position::new(1.5, y, 1.5),
            DVec3::ZERO,
            0.0,
            0.0,
            0,
        );
        non_living
    }

    /// `MinecartItem.useOn` under `minecart_improvements` fails where a cart
    /// already stands; without it the rail takes another.
    #[test]
    fn a_minecart_fails_on_another_under_minecart_improvements() {
        let hit = BlockHitResult {
            block_pos: BlockPos::new(1, 64, 1),
            face: Direction::Up,
            hit_point: dvec3(1.5, 64.0625, 1.5),
        };
        let mut non_living = cart_over_the_target(64.1);
        let place = |non_living: &NonLivingStore| {
            place_world("rail", &EntityStore::new(), non_living, |world| {
                InteractionState::new().minecart_use_on(world, hit)
            })
        };
        assert_eq!(place(&non_living), UseResult::Success { swing: true });
        non_living.set_experimental_minecarts(true);
        assert_eq!(place(&non_living), UseResult::Fail);
    }

    /// `AbstractBoat.canVehicleCollide`: a pushable minecart blocks a boat.
    #[test]
    fn a_boat_fails_on_a_minecart() {
        let carts = cart_over_the_target(65.0);
        assert_eq!(
            boat_over_in("stone", &EntityStore::new(), &carts),
            UseResult::Fail
        );
    }

    #[test]
    fn a_boat_goes_on_water_or_a_block_and_passes_on_air() {
        let swung = UseResult::Success { swing: true };
        assert_eq!(boat_over("water"), swung);
        assert_eq!(boat_over("stone"), swung);
        assert_eq!(boat_over("air"), UseResult::Pass);
    }

    #[test]
    fn a_boat_fails_where_a_shulker_or_pushable_mob_stands() {
        for kind in [EntityKind::Shulker, EntityKind::Pig] {
            assert_eq!(boat_over_with("stone", Some(kind)), UseResult::Fail);
        }
    }

    #[test]
    fn a_boat_passes_when_the_eye_is_inside_a_pickable_entity() {
        let armor_stand = boat_over_with("stone", Some(EntityKind::ArmorStand));
        assert_eq!(armor_stand, UseResult::Pass);
    }

    #[test]
    fn a_bed_ends_the_click_after_its_one_packet() {
        use crate::net::sender::Outbound;

        let (result, mut rx) = use_on("red_bed", &[], Some(ItemKind::Stick));
        assert_eq!(result, UseResult::Success { swing: false });
        let Outbound::Packet(packet) = rx.try_recv().expect("use packet") else {
            panic!("expected structured packet");
        };
        assert!(matches!(*packet, GamePacket::UseItemOn { .. }));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn a_lectern_takes_a_book_and_passes_an_empty_hand_on() {
        let empty = [("has_book", "false")];
        let swung = |swing| UseResult::Success { swing };
        assert_eq!(use_on("lectern", &empty, None).0, UseResult::Pass);
        assert_eq!(
            use_on("lectern", &empty, Some(ItemKind::Stick)).0,
            swung(false)
        );
        assert_eq!(
            use_on("lectern", &empty, Some(ItemKind::WritableBook)).0,
            swung(true)
        );
        let book = [("has_book", "true")];
        assert_eq!(use_on("lectern", &book, None).0, swung(true));
        assert_eq!(
            use_on("lectern", &book, Some(ItemKind::WrittenBook)).0,
            swung(true)
        );
    }

    #[test]
    fn a_creative_attack_waits_the_break_cooldown() {
        use crate::net::sender::Outbound;

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let sender = PacketSender::new(tx);
        let mut state = InteractionState::new();
        state.attack(&sender, 7, false);
        assert_eq!(state.destroy_delay, 0);
        state.attack(&sender, 7, true);
        assert_eq!(state.destroy_delay, DESTROY_COOLDOWN);
        assert_eq!(state.attack_strength_ticker, 0);
        for _ in 0..2 {
            let Ok(Outbound::Raw(bytes)) = rx.try_recv() else {
                panic!("expected a raw attack packet");
            };
            assert_eq!(bytes, wire::encode_attack(7));
        }
    }

    /// Frames and paintings take the pick like any entity
    /// (`BlockAttachedEntity.isPickable`).
    /// `Projectile.isPickable` for a `#redirectable_projectile`, its box
    /// grown by a pick radius of 1.
    #[test]
    fn a_fireball_is_picked_within_its_pick_radius() {
        let mut store = NonLivingStore::new();
        for (id, kind, x) in [
            (4, EntityKind::Fireball, 0.0),
            (5, EntityKind::Snowball, 3.0),
        ] {
            store.spawn(
                id,
                kind,
                uuid::Uuid::nil(),
                Position::new(x, 1.0, 3.0),
                DVec3::ZERO,
                0.0,
                0.0,
                0,
            );
        }
        let pick = |from: DVec3| {
            nearest_entity_hit(
                from,
                from + DVec3::Z * 6.0,
                &EntityStore::new(),
                &store,
                &|_| false,
                &|_| false,
            )
            .map(|hit| hit.entity_id)
        };
        // 1.4 blocks to the side: outside the 1x1 box, inside the pick radius.
        assert_eq!(pick(DVec3::new(1.4, 1.5, 0.0)), Some(4));
        // A snowball isn't pickable.
        assert_eq!(pick(DVec3::new(3.0, 1.1, 0.0)), None);
    }

    #[test]
    fn item_frames_are_picked() {
        let mut hanging = NonLivingStore::new();
        // Facing south (3), on the block at z = 2: its box sits at z
        // 2.0..2.0625.
        hanging.spawn(
            4,
            EntityKind::ItemFrame,
            uuid::Uuid::nil(),
            Position::new(0.0, 1.0, 2.0),
            DVec3::ZERO,
            0.0,
            0.0,
            3,
        );
        let from = DVec3::new(0.5, 1.5, 5.0);
        let hit = nearest_entity_hit(
            from,
            from - DVec3::Z * 5.0,
            &EntityStore::new(),
            &hanging,
            &|_| false,
            &|_| false,
        );
        assert_eq!(hit.map(|hit| hit.entity_id), Some(4));
    }

    /// `ProjectileUtil.getEntityHitResult`: the ray passes the cart the
    /// player rides, but takes it when it started inside another box.
    #[test]
    fn the_players_own_vehicle_is_passed() {
        let mut carts = NonLivingStore::new();
        for (id, z) in [(4, 0.0), (5, 2.0)] {
            carts.spawn(
                id,
                EntityKind::Minecart,
                uuid::Uuid::nil(),
                Position::new(0.5, 1.0, z + 0.5),
                DVec3::ZERO,
                0.0,
                0.0,
                0,
            );
        }
        let pick = |from: DVec3, ridden: i32| {
            nearest_entity_hit(
                from,
                from + DVec3::Z * 5.0,
                &EntityStore::new(),
                &carts,
                &|_| false,
                &|id| id == ridden,
            )
            .map(|hit| hit.entity_id)
        };
        let outside = DVec3::new(0.5, 1.3, -1.0);
        assert_eq!(pick(outside, 4), Some(5));
        assert_eq!(pick(outside, 5), Some(4));
        // Once the ray starts inside cart 4, the ridden cart 5 after it
        // takes the hit.
        assert_eq!(pick(DVec3::new(0.5, 1.3, 0.5), 5), Some(5));
    }

    /// `Player.isPickable`: a spectator lets the ray through.
    #[test]
    fn spectators_are_not_picked() {
        let mut entities = EntityStore::new();
        entities.spawn_living(
            2,
            EntityKind::Player,
            Position::new(0.0, 0.0, 3.0),
            LookDirection::default(),
            uuid::Uuid::nil(),
        );
        let none = NonLivingStore::new();
        let (from, to) = (DVec3::new(0.0, 1.0, 0.0), DVec3::new(0.0, 1.0, 6.0));
        let pick = |spectating: bool| {
            nearest_entity_hit(from, to, &entities, &none, &|_| spectating, &|_| false)
                .map(|h| h.entity_id)
        };
        assert_eq!(pick(false), Some(2));
        assert_eq!(pick(true), None);
    }

    /// `EnderDragonPart.isPickable`: the ray hits a part, numbered after the
    /// dragon, never the dragon's own box.
    #[test]
    fn the_dragon_is_picked_by_its_parts() {
        let mut entities = EntityStore::new();
        let position = Position::new(0.0, 64.0, 10.0);
        entities.spawn_living(
            10,
            EntityKind::EnderDragon,
            position,
            LookDirection::default(),
            uuid::Uuid::nil(),
        );
        let dragon = entities.living.get_mut(&10).unwrap();
        dragon.ender_dragon.phase = 0;
        dragon
            .ender_dragon
            .tick(*position, 0.0, DVec3::ZERO, false, false, false);
        let none = NonLivingStore::new();
        let pick = |x: f64, y: f64| {
            nearest_entity_hit(
                DVec3::new(x, y, 0.0),
                DVec3::new(x, y, 20.0),
                &entities,
                &none,
                &|_| false,
                &|_| false,
            )
            .map(|hit| hit.entity_id)
        };
        // At yaw 0 the head and neck sit 6.5 and 5.5 toward -z, the first wing
        // 4.5 toward +x. The head and neck boxes both start at z = 3: the
        // first listed wins the tie.
        assert_eq!(pick(0.0, 64.5), Some(11));
        assert_eq!(pick(1.0, 66.0), Some(12));
        assert_eq!(pick(4.5, 67.0), Some(17));
        // Inside the dragon's box but past every part.
        assert_eq!(pick(7.5, 64.5), None);

        // From inside both, the part wins over a higher id.
        entities.spawn_living(
            50,
            EntityKind::Zombie,
            Position::new(0.0, 64.0, 9.5),
            LookDirection::default(),
            uuid::Uuid::nil(),
        );
        let inside = DVec3::new(0.0, 65.0, 9.5);
        let hit = nearest_entity_hit(
            inside,
            inside + DVec3::Z,
            &entities,
            &none,
            &|_| false,
            &|_| false,
        );
        assert_eq!(hit.map(|hit| hit.entity_id), Some(13));
    }

    #[test]
    fn equally_near_entities_resolve_to_the_lower_id() {
        let mut entities = EntityStore::new();
        for id in [9, 3, 12, 5] {
            entities.spawn_living(
                id,
                EntityKind::Husk,
                Position::new(0.0, 0.0, 3.0),
                LookDirection::default(),
                uuid::Uuid::nil(),
            );
        }
        let none = NonLivingStore::new();
        let hit = nearest_entity_hit(
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::new(0.0, 1.0, 6.0),
            &entities,
            &none,
            &|_| false,
            &|_| false,
        );
        assert_eq!(hit.map(|hit| hit.entity_id), Some(3));

        // From inside their boxes the last one wins.
        let inside = DVec3::new(0.0, 0.2, 3.0);
        let pick = |entities: &EntityStore| {
            nearest_entity_hit(
                inside,
                inside + DVec3::Z,
                entities,
                &none,
                &|_| false,
                &|_| false,
            )
            .map(|hit| hit.entity_id)
        };
        assert_eq!(pick(&entities), Some(12));

        // A sulfur cube holding a block can't be picked from inside it.
        entities.living.get_mut(&12).unwrap().entity_type = EntityKind::SulfurCube;
        assert_eq!(pick(&entities), Some(12));
        entities.living.get_mut(&12).unwrap().equipment.insert(
            EquipmentSlot::Body,
            pomme_item::ItemStack::Present(ItemStackData::new(ItemKind::Tnt, 1)),
        );
        assert_eq!(pick(&entities), Some(9));
    }

    #[test]
    fn pick_dispatches_current_target_and_ignores_miss() {
        use crate::net::sender::Outbound;

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let sender = PacketSender::new(tx);
        let mut interaction = InteractionState::new();

        interaction.target = Some(HitResult::Block(BlockHitResult {
            block_pos: BlockPos::new(-1, 64, 3),
            face: Direction::North,
            hit_point: DVec3::ZERO,
        }));
        interaction.pick_block_or_entity(&sender, true);
        match rx.try_recv().expect("block pick packet") {
            Outbound::Raw(bytes) => {
                assert_eq!(bytes, wire::encode_pick_item_from_block(-1, 64, 3, true))
            }
            _ => panic!("pick packet must use raw encoding"),
        }

        interaction.target = Some(HitResult::Entity(EntityHitResult {
            entity_id: 300,
            location: DVec3::ZERO,
            entity_pos: DVec3::ZERO,
        }));
        interaction.pick_block_or_entity(&sender, false);
        match rx.try_recv().expect("entity pick packet") {
            Outbound::Raw(bytes) => {
                assert_eq!(bytes, wire::encode_pick_item_from_entity(300, false));
            }
            _ => panic!("pick packet must use raw encoding"),
        }

        interaction.target = None;
        interaction.pick_block_or_entity(&sender, false);
        assert!(matches!(
            rx.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ));
    }

    #[test]
    fn ray_over_partial_block_misses_but_ray_onto_it_hits() {
        let slab_height = 0.5;
        let block = DVec3::ZERO;
        let bottom_slab: [LocalBox; 1] = [[0.0, 0.0, 0.0, 1.0, slab_height, 1.0]];
        let origin = dvec3(-1.0, 1.5, 0.5);

        let over_the_slab = origin + dvec3(4.0, -1.4, 0.0);
        let slab_hit = clip_shape(origin, over_the_slab, block, &bottom_slab);
        assert!(slab_hit.is_none());

        let onto_the_slab = origin + dvec3(3.0, -2.75, 0.0);
        let (hit_point, face) = clip_shape(origin, onto_the_slab, block, &bottom_slab).unwrap();
        let tolerance = 1e-9;
        let is_on_slab_surface = (hit_point.y - slab_height).abs() < tolerance;
        assert!(is_on_slab_surface, "hit {hit_point:?}");
        assert_eq!(face, Direction::Up);
    }

    /// Vanilla `VoxelShape.clip` reports the inside case at the probe point,
    /// not at the ray's origin.
    #[test]
    fn ray_starting_inside_partial_block_hits_immediately() {
        let block = DVec3::ZERO;
        let bottom_slab: [LocalBox; 1] = [[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]];
        let inside_the_slab = dvec3(0.5, 0.25, 0.5);
        let ray = dvec3(0.0, -4.0, 0.0);

        let (hit_point, face) =
            clip_shape(inside_the_slab, inside_the_slab + ray, block, &bottom_slab).unwrap();
        assert_eq!(hit_point, inside_the_slab + ray * INSIDE_PROBE_FRACTION);
        assert_eq!(face, Direction::Up);
    }

    /// A ray starting on a face it travels into stops there (the probe is
    /// inside), where a plain box clip rejects the zero-length entry.
    #[test]
    fn ray_starting_on_a_face_stops_there() {
        let cube: [LocalBox; 1] = [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]];
        let on_face = DVec3::new(0.5, 0.5, 0.0);
        let ray = DVec3::new(0.0, 0.0, 1.0);
        let (hit_point, _) = clip_shape(on_face, on_face + ray, DVec3::ZERO, &cube).unwrap();
        assert_eq!(hit_point, on_face + ray * INSIDE_PROBE_FRACTION);
        // Too short a ray has no direction to clip along.
        assert!(clip_shape(on_face, on_face + ray * 1.0e-4, DVec3::ZERO, &cube).is_none());
    }

    /// Vanilla clips straight through an empty shape (`LiquidBlock.getShape`),
    /// so the caller walks on to the block behind it.
    #[test]
    fn ray_passes_through_an_empty_shape() {
        let block = DVec3::ZERO;
        let from = dvec3(0.5, 2.0, 0.5);
        assert!(clip_shape(from, from + dvec3(0.0, -4.0, 0.0), block, &[]).is_none());
    }

    fn set_attribute(attributes: &mut AttributeMap, attribute: AttributeKind, base: f64) {
        assert!(attributes.apply_snapshot(&AttributeSnapshot {
            attribute,
            base,
            modifiers: vec![],
        }));
    }

    fn effects(entries: &[(u32, i32)]) -> ActiveMobEffects {
        let mut effects = ActiveMobEffects::default();
        for &(effect_id, amplifier) in entries {
            effects.update(MobEffectInstance {
                effect_id,
                amplifier,
                duration: 200,
                ambient: false,
                show_icon: true,
            });
        }
        effects
    }

    /// `destroy_speed` on the ground, dry, on the native protocol.
    fn native_speed(speed: f32, attributes: &AttributeMap, effects: &ActiveMobEffects) -> f32 {
        destroy_speed(
            speed,
            true,
            attributes,
            effects,
            false,
            NATIVE.protocol,
            LegacyMiningEnchantments::default(),
        )
    }

    #[test]
    fn attack_delay_uses_synced_attack_speed_attribute() {
        let mut attributes = AttributeMap::player();
        set_attribute(&mut attributes, AttributeKind::AttackSpeed, 1.6);
        assert_eq!(attack_strength_delay(&attributes), 12.5);
    }

    #[test]
    fn destroy_speed_matches_vanilla_modifier_order() {
        let mut attributes = AttributeMap::player();
        set_attribute(&mut attributes, AttributeKind::MiningEfficiency, 3.0);
        set_attribute(&mut attributes, AttributeKind::BlockBreakSpeed, 2.0);
        let effects = effects(&[(HASTE, 1), (MINING_FATIGUE, 0)]);

        // (6 + 3) * haste 1.4 * fatigue 0.3 * break 2 * submerged 0.2 /
        // airborne 5
        let speed = destroy_speed(
            6.0,
            false,
            &attributes,
            &effects,
            true,
            NATIVE.protocol,
            LegacyMiningEnchantments::default(),
        );
        assert!((speed - 0.3024).abs() < 1.0e-6, "speed={speed}");
    }

    #[test]
    fn mining_efficiency_only_applies_when_tool_speed_exceeds_one() {
        let mut attributes = AttributeMap::player();
        set_attribute(&mut attributes, AttributeKind::MiningEfficiency, 100.0);
        let effects = ActiveMobEffects::default();

        assert_eq!(native_speed(1.0, &attributes, &effects), 1.0);
        assert_eq!(native_speed(2.0, &attributes, &effects), 102.0);
    }

    #[test]
    fn conduit_power_uses_same_dig_speed_multiplier_as_haste() {
        let effects = effects(&[(CONDUIT_POWER, 2)]);
        assert_eq!(native_speed(2.0, &AttributeMap::player(), &effects), 3.2);
    }

    #[test]
    fn legacy_mining_uses_direct_efficiency_and_aqua_affinity() {
        let mut attributes = AttributeMap::player();
        set_attribute(&mut attributes, AttributeKind::BlockBreakSpeed, 2.0);
        let effects = ActiveMobEffects::default();
        let legacy = LegacyMiningEnchantments {
            efficiency: 3,
            aqua_affinity: false,
        };

        // (6 + 3^2 + 1) * break 2 / underwater 5
        assert_eq!(
            destroy_speed(6.0, true, &attributes, &effects, true, 766, legacy),
            6.4
        );
        assert_eq!(
            destroy_speed(
                6.0,
                true,
                &attributes,
                &effects,
                true,
                766,
                LegacyMiningEnchantments {
                    aqua_affinity: true,
                    ..legacy
                },
            ),
            32.0
        );
        // 1.20.4 predates BLOCK_BREAK_SPEED.
        assert_eq!(
            destroy_speed(6.0, true, &attributes, &effects, false, 765, legacy),
            16.0
        );
    }

    #[test]
    fn legacy_creative_entity_reach_is_preserved_before_range_attributes() {
        let attributes = AttributeMap::player();
        assert_eq!(interaction_ranges(&attributes, false, 765), (4.5, 3.0));
        assert_eq!(interaction_ranges(&attributes, true, 765), (5.0, 6.0));
        assert_eq!(
            interaction_ranges(&attributes, true, NATIVE.protocol),
            (4.5, 3.0)
        );
    }

    fn seed_standard_tool_tags(
        block_state_table: BlockStateTable,
    ) -> (BlockTags, Vec<(String, Vec<i32>)>) {
        let entries: &[(&str, &[&str])] = &[
            ("mineable/pickaxe", &["stone"]),
            ("mineable/shovel", &["dirt"]),
            ("mineable/axe", &["oak_log"]),
            ("mineable/hoe", &["hay_block"]),
            ("incorrect_for_wooden_tool", &[]),
            ("incorrect_for_stone_tool", &[]),
            ("incorrect_for_copper_tool", &[]),
            ("incorrect_for_iron_tool", &[]),
            ("incorrect_for_diamond_tool", &[]),
            ("incorrect_for_gold_tool", &[]),
            ("incorrect_for_netherite_tool", &[]),
            ("sword_instantly_mines", &[]),
            ("sword_efficient", &[]),
        ];
        let tags = block_tags_for_test(block_state_table, entries);
        let names: Vec<_> = (0..)
            .map_while(|id| block_state_table.registry_name(id))
            .collect();
        let raw_tags = entries
            .iter()
            .map(|(tag, blocks)| {
                let ids = blocks
                    .iter()
                    .map(|block| names.iter().position(|name| name == block).unwrap() as i32)
                    .collect();
                (format!("minecraft:{tag}"), ids)
            })
            .collect();
        (tags, raw_tags)
    }

    #[test]
    fn runtime_destroy_progress_differs_by_tool() {
        let block_state_table = BlockStateTable::native();
        let (_, tags) = seed_standard_tool_tags(block_state_table);
        let stone = block_state_table
            .first_state_of("stone")
            .expect("stone state");
        let mut block_registry = BlockRegistry::native();
        block_registry.replace_tags(tags);
        let attributes = AttributeMap::player();
        let effects = ActiveMobEffects::default();
        let progress = |kind: Option<ItemKind>| {
            let stack = kind.map(|kind| ItemStackData::new(kind, 1));
            destroy_progress(
                &block_registry,
                stone,
                true,
                false,
                stack.as_ref(),
                &attributes,
                &effects,
                false,
                LegacyMiningEnchantments::default(),
            )
        };
        let hand_progress = progress(None);
        let wooden_progress = progress(Some(ItemKind::WoodenPickaxe));
        let iron_progress = progress(Some(ItemKind::IronPickaxe));

        assert!(hand_progress < wooden_progress);
        assert!(wooden_progress < iron_progress);
    }

    #[test]
    fn standard_pickaxe_tiers_match_vanilla_26_2_speeds() {
        let (tags, _) = seed_standard_tool_tags(BlockStateTable::native());
        for (kind, expected) in [
            (ItemKind::WoodenPickaxe, 2.0),
            (ItemKind::StonePickaxe, 4.0),
            (ItemKind::CopperPickaxe, 5.0),
            (ItemKind::IronPickaxe, 6.0),
            (ItemKind::DiamondPickaxe, 8.0),
            (ItemKind::GoldenPickaxe, 12.0),
            (ItemKind::NetheritePickaxe, 9.0),
        ] {
            let stack = ItemStackData::new(kind, 1);
            let tool =
                stack_tool(&stack, NATIVE.protocol).expect("pickaxe has a native tool component");
            assert_eq!(tool.mining_speed("stone", &tags), expected, "{kind:?}");
        }
    }

    #[test]
    fn standard_tool_families_use_native_block_tags() {
        let (tags, _) = seed_standard_tool_tags(BlockStateTable::native());
        for (item, block_name, expected) in [
            (ItemKind::IronPickaxe, "stone", 6.0),
            (ItemKind::IronShovel, "dirt", 6.0),
            (ItemKind::IronAxe, "oak_log", 6.0),
            (ItemKind::IronHoe, "hay_block", 6.0),
            (ItemKind::IronSword, "cobweb", 15.0),
        ] {
            let stack = ItemStackData::new(item, 1);
            let tool = stack_tool(&stack, NATIVE.protocol)
                .expect("standard tool has a native tool component");
            assert_eq!(tool.mining_speed(block_name, &tags), expected, "{item:?}");
        }
    }

    #[test]
    fn iron_pickaxe_default_tool_uses_native_tags() {
        let (tags, _) = seed_standard_tool_tags(BlockStateTable::native());
        let pickaxe = ItemStackData::new(ItemKind::IronPickaxe, 1);
        let tool = stack_tool(&pickaxe, NATIVE.protocol)
            .expect("iron pickaxe has a native tool component");
        assert_eq!(tool.mining_speed("stone", &tags), 6.0);
        assert!(tool.correct_for_drops("stone", &tags, NATIVE.protocol));
        assert_eq!(tool.mining_speed("dirt", &tags), 1.0);
        assert!(!tool.correct_for_drops("dirt", &tags, NATIVE.protocol));
    }
}
