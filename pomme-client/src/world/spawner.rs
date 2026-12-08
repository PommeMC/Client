use std::sync::{Arc, OnceLock};

use glam::DVec3;
use pomme_registry::builtin::EntityKind;
use simdnbt::owned::NbtCompound;

use crate::entity::{LivingEntity, saved_int};

const DEFAULT_SPAWN_DELAY: i32 = 20;
const DEFAULT_MIN_SPAWN_DELAY: i32 = 200;
const DEFAULT_REQUIRED_PLAYER_RANGE: i32 = 16;
const SPAWN_EVENT: u8 = 1;
const SPIN_SPEED: f32 = 1000.0;
const SPIN_BASE_DELAY: i32 = 200;
const SPIN_TO_DEGREES: f32 = 10.0;
const TRIAL_SLOW_SPIN: f64 = 200.0;
const TRIAL_FAST_SPIN: f64 = 1000.0;

/// The spinning mob of a spawner, `BaseSpawner.displayEntity` or
/// `TrialSpawnerStateData.displayEntity`.
#[derive(Clone, Default)]
pub struct SpawnDisplay {
    pub kind: Option<EntityKind>,
    /// The display entity's whole compound, what `loadEntityRecursive` reads
    /// its state from.
    pub data: NbtCompound,
    /// Built from `data` when first drawn.
    entity: OnceLock<Arc<LivingEntity>>,
}

impl SpawnDisplay {
    fn new(entity: Option<&NbtCompound>) -> Self {
        Self {
            kind: entity.and_then(|entity| entity.string("id")?.to_str().parse().ok()),
            data: entity.cloned().unwrap_or_default(),
            entity: OnceLock::new(),
        }
    }

    /// `getOrCreateDisplayEntity`, with `build` making it.
    pub fn entity(&self, build: impl FnOnce() -> LivingEntity) -> &LivingEntity {
        self.entity.get_or_init(|| Arc::new(build()))
    }
}

/// `BaseSpawner.spin` and `oSpin`.
#[derive(Clone, Copy, Default)]
struct Spin {
    current: f64,
    previous: f64,
}

impl Spin {
    fn hold(&mut self) {
        self.previous = self.current;
    }

    fn advance(&mut self, step: f64) {
        self.previous = self.current;
        self.current = (self.current + step) % 360.0;
    }

    fn degrees(self, partial_tick: f32) -> f32 {
        (self.previous + (self.current - self.previous) * f64::from(partial_tick)) as f32
            * SPIN_TO_DEGREES
    }
}

#[derive(Clone)]
pub struct Spawner {
    spawn_delay: i32,
    min_spawn_delay: i32,
    required_player_range: i32,
    pub display: SpawnDisplay,
    spin: Spin,
}

/// `TrialSpawnerState`, as far as the client reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TrialSpawnerState {
    Inactive,
    WaitingForPlayers,
    Active,
    WaitingForRewardEjection,
    EjectingReward,
    Cooldown,
}

impl TrialSpawnerState {
    /// `TrialSpawnerBlockEntity.getState`: a block without the property is
    /// inactive.
    pub fn from_property(name: Option<&str>) -> Self {
        match name {
            Some("waiting_for_players") => Self::WaitingForPlayers,
            Some("active") => Self::Active,
            Some("waiting_for_reward_ejection") => Self::WaitingForRewardEjection,
            Some("ejecting_reward") => Self::EjectingReward,
            Some("cooldown") => Self::Cooldown,
            _ => Self::Inactive,
        }
    }

    /// `TrialSpawnerState.isCapableOfSpawning`.
    pub fn is_capable_of_spawning(self) -> bool {
        matches!(self, Self::WaitingForPlayers | Self::Active)
    }

    /// `TrialSpawner.tickClient`'s ambient sound, which the ominous block
    /// changes.
    pub fn ambient_sound(ominous: bool) -> &'static str {
        if ominous {
            "block.trial_spawner.ambient_ominous"
        } else {
            "block.trial_spawner.ambient"
        }
    }

    /// `TrialSpawnerState.spinningMobSpeed`, none when
    /// `hasSpinningMob` is false.
    pub fn spinning_mob_speed(self) -> Option<f64> {
        match self {
            Self::WaitingForPlayers => Some(TRIAL_SLOW_SPIN),
            Self::Active => Some(TRIAL_FAST_SPIN),
            _ => None,
        }
    }
}

/// `LevelEventHandler`'s trial spawner events that play a sound: its event
/// name and volume.
pub fn trial_spawner_event_sound(event_type: u32, data: u32) -> Option<(&'static str, f32)> {
    match event_type {
        3012 => Some(("block.trial_spawner.spawn_mob", 1.0)),
        3013 | 3019 => Some(("block.trial_spawner.detect_player", 1.0)),
        3014 => Some(("block.trial_spawner.eject_item", 1.0)),
        3020 => Some((
            "block.trial_spawner.ominous_activate",
            if data == 0 { 0.3 } else { 1.0 },
        )),
        3021 => Some(("block.trial_spawner.spawn_item", 1.0)),
        _ => None,
    }
}

/// A trial spawner's display mob and spin.
#[derive(Clone)]
pub struct TrialSpawner {
    pub display: SpawnDisplay,
    next_mob_spawns_at: i64,
    spin: Spin,
}

impl Spawner {
    pub fn from_nbt(nbt: &NbtCompound) -> Self {
        let int = |key: &str, default: i32| saved_int(nbt, key).unwrap_or(default);
        Self {
            // `getShortOr` cuts it to a short.
            spawn_delay: i32::from(int("Delay", DEFAULT_SPAWN_DELAY) as i16),
            min_spawn_delay: int("MinSpawnDelay", DEFAULT_MIN_SPAWN_DELAY),
            required_player_range: int("RequiredPlayerRange", DEFAULT_REQUIRED_PLAYER_RANGE),
            display: SpawnDisplay::new(spawn_data_entity(nbt.compound("SpawnData"))),
            spin: Spin::default(),
        }
    }

    /// `BaseSpawner.load` leaves the spin of the spawner it reloads alone.
    pub fn keep_spin(&mut self, old: &Self) {
        self.spin = old.spin;
    }

    pub fn is_near_player(&self, pos: DVec3, mut players: impl Iterator<Item = DVec3>) -> bool {
        let range = f64::from(self.required_player_range);
        let center = pos + DVec3::splat(0.5);
        players.any(|player| range < 0.0 || player.distance_squared(center) < range * range)
    }

    /// `BaseSpawner.clientTick`. Returns whether it throws smoke and flame
    /// this tick.
    pub fn tick(&mut self, near_player: bool) -> bool {
        if !near_player {
            self.spin.hold();
            return false;
        }
        if self.display.kind.is_none() {
            return false;
        }
        if self.spawn_delay > 0 {
            self.spawn_delay -= 1;
        }
        let step = SPIN_SPEED / (self.spawn_delay + SPIN_BASE_DELAY) as f32;
        self.spin.advance(f64::from(step));
        true
    }

    pub fn trigger_event(&mut self, id: u8) {
        if id == SPAWN_EVENT {
            self.spawn_delay = self.min_spawn_delay;
        }
    }

    pub fn spin_degrees(&self, partial_tick: f32) -> f32 {
        self.spin.degrees(partial_tick)
    }
}

impl TrialSpawner {
    /// A trial spawner's update tag: `spawn_data` and, while active,
    /// `next_mob_spawns_at`.
    pub fn from_nbt(nbt: &NbtCompound) -> Self {
        Self {
            display: SpawnDisplay::new(
                nbt.compound("spawn_data")
                    .and_then(|spawn_data| spawn_data.compound("entity")),
            ),
            next_mob_spawns_at: nbt.long("next_mob_spawns_at").unwrap_or(0),
            spin: Spin::default(),
        }
    }

    /// `TrialSpawner.load` leaves the spin and the display entity it already
    /// made alone.
    pub fn keep_from(&mut self, old: &Self) {
        self.spin = old.spin;
        if old.display.entity.get().is_some() {
            self.display = old.display.clone();
        }
    }

    /// `TrialSpawner.tickClient`'s spin.
    // TODO: `tickClient` also emits the state's flame and smoke particles.
    pub fn tick(&mut self, state: TrialSpawnerState, game_time: i64) {
        if let Some(speed) = state.spinning_mob_speed() {
            let delay = (self.next_mob_spawns_at - game_time).max(0) as f64;
            self.spin
                .advance(speed / (delay + f64::from(SPIN_BASE_DELAY)));
        }
    }

    pub fn spin_degrees(&self, partial_tick: f32) -> f32 {
        self.spin.degrees(partial_tick)
    }
}

/// `SpawnData`'s `entity` compound, or `SpawnData` itself on servers from
/// before that compound.
fn spawn_data_entity(spawn_data: Option<&NbtCompound>) -> Option<&NbtCompound> {
    let spawn_data = spawn_data?;
    Some(spawn_data.compound("entity").unwrap_or(spawn_data))
}

#[cfg(test)]
mod tests {
    use simdnbt::owned::NbtTag;
    use uuid::Uuid;

    use super::*;
    use crate::entity::components::{LookDirection, Position};

    fn data(entity: &str, nested: bool) -> NbtCompound {
        let mut entity_tag = NbtCompound::new();
        entity_tag.insert("id", NbtTag::String(entity.into()));
        let mut spawn_data = NbtCompound::new();
        if nested {
            spawn_data.insert("entity", NbtTag::Compound(entity_tag));
        } else {
            spawn_data = entity_tag;
        }
        let mut nbt = NbtCompound::new();
        nbt.insert("SpawnData", NbtTag::Compound(spawn_data));
        nbt
    }

    #[test]
    fn reads_the_display_type_from_either_layout() {
        for nested in [true, false] {
            let spawner = Spawner::from_nbt(&data("minecraft:zombie", nested));
            assert_eq!(spawner.display.kind, Some(EntityKind::Zombie));
        }
        assert_eq!(Spawner::from_nbt(&NbtCompound::new()).display.kind, None);
        let mut spawn_data = data("minecraft:sheep", true);
        let entity = spawn_data
            .compound("SpawnData")
            .and_then(|d| d.compound("entity"));
        assert_eq!(
            entity.and_then(|e| e.string("id")).map(|id| id.to_str()),
            Some("minecraft:sheep".into())
        );
        spawn_data.insert("Unrelated", NbtTag::Byte(1));
        let spawner = Spawner::from_nbt(&spawn_data);
        assert_eq!(
            spawner
                .display
                .data
                .string("id")
                .map(|id| id.to_str().into_owned()),
            Some("minecraft:sheep".to_owned())
        );
        assert_eq!(
            Spawner::from_nbt(&data("minecraft:nothing", true))
                .display
                .kind,
            None
        );
    }

    #[test]
    fn spins_faster_as_the_delay_runs_out() {
        let mut spawner = Spawner::from_nbt(&data("zombie", true));
        assert!(spawner.tick(true));
        let first = spawner.spin.current;
        assert_eq!(first, f64::from(1000.0_f32 / 219.0));
        for _ in 0..19 {
            spawner.tick(true);
        }
        let before = spawner.spin.current;
        spawner.tick(true);
        assert_eq!(spawner.spawn_delay, 0);
        assert!(spawner.spin.current - before > first);
        spawner.tick(true);
        assert_eq!(spawner.spawn_delay, 0);
    }

    #[test]
    fn stands_still_without_a_player_or_a_display() {
        let mut spawner = Spawner::from_nbt(&data("zombie", true));
        spawner.tick(true);
        assert!(!spawner.tick(false));
        assert_eq!(
            spawner.spin_degrees(0.5),
            spawner.spin.current as f32 * 10.0
        );
        let mut empty = Spawner::from_nbt(&NbtCompound::new());
        assert!(!empty.tick(true));
        assert_eq!(empty.spin.current, 0.0);
    }

    #[test]
    fn a_spawn_event_resets_the_delay() {
        let mut spawner = Spawner::from_nbt(&data("zombie", true));
        spawner.trigger_event(2);
        assert_eq!(spawner.spawn_delay, 20);
        spawner.trigger_event(1);
        assert_eq!(spawner.spawn_delay, 200);
    }

    #[test]
    fn reads_its_delays_from_any_number_tag() {
        let mut nbt = data("zombie", true);
        nbt.insert("RequiredPlayerRange", NbtTag::Int(4));
        nbt.insert("MinSpawnDelay", NbtTag::Short(50));
        nbt.insert("Delay", NbtTag::Int(70_000));
        let spawner = Spawner::from_nbt(&nbt);
        assert_eq!(spawner.required_player_range, 4);
        assert_eq!(spawner.min_spawn_delay, 50);
        assert_eq!(spawner.spawn_delay, i32::from(70_000_i32 as i16));
    }

    #[test]
    fn a_player_in_range_is_near() {
        let spawner = Spawner::from_nbt(&data("zombie", true));
        let at = |x| std::iter::once(DVec3::new(x, 0.5, 0.5));
        assert!(spawner.is_near_player(DVec3::ZERO, at(15.0)));
        assert!(!spawner.is_near_player(DVec3::ZERO, at(16.5)));
        assert!(!spawner.is_near_player(DVec3::ZERO, std::iter::empty()));
    }

    #[test]
    fn reloading_keeps_the_spin() {
        let mut old = Spawner::from_nbt(&data("zombie", true));
        old.tick(true);
        old.tick(true);
        let mut reloaded = Spawner::from_nbt(&data("skeleton", true));
        reloaded.keep_spin(&old);
        assert_eq!(reloaded.spin_degrees(1.0), old.spin_degrees(1.0));
        assert_eq!(reloaded.display.kind, Some(EntityKind::Skeleton));
    }

    fn trial_data(entity: &str, next_mob_spawns_at: i64) -> NbtCompound {
        let mut entity_tag = NbtCompound::new();
        entity_tag.insert("id", NbtTag::String(entity.into()));
        let mut spawn_data = NbtCompound::new();
        spawn_data.insert("entity", NbtTag::Compound(entity_tag));
        let mut nbt = NbtCompound::new();
        nbt.insert("spawn_data", NbtTag::Compound(spawn_data));
        nbt.insert("next_mob_spawns_at", NbtTag::Long(next_mob_spawns_at));
        nbt
    }

    #[test]
    fn a_trial_spawner_reads_its_display_from_its_update_tag() {
        let trial = TrialSpawner::from_nbt(&trial_data("minecraft:zombie", 90));
        assert_eq!(trial.display.kind, Some(EntityKind::Zombie));
        assert_eq!(trial.next_mob_spawns_at, 90);
        assert_eq!(
            TrialSpawner::from_nbt(&NbtCompound::new()).display.kind,
            None
        );
    }

    #[test]
    fn a_trial_spawner_spins_only_in_the_states_with_a_mob() {
        let mut trial = TrialSpawner::from_nbt(&trial_data("zombie", 100));
        trial.tick(TrialSpawnerState::Cooldown, 0);
        assert_eq!(trial.spin.current, 0.0);
        trial.tick(TrialSpawnerState::WaitingForPlayers, 100);
        assert_eq!(trial.spin.current, 200.0 / 200.0);
        trial.tick(TrialSpawnerState::Active, 0);
        assert_eq!(trial.spin.current, 1.0 + 1000.0 / 300.0);
        assert_eq!(trial.spin.previous, 1.0);
    }

    #[test]
    fn trial_spawner_events_pick_their_sound() {
        assert_eq!(
            trial_spawner_event_sound(3013, 2),
            Some(("block.trial_spawner.detect_player", 1.0))
        );
        assert_eq!(
            trial_spawner_event_sound(3019, 0),
            trial_spawner_event_sound(3013, 0)
        );
        assert_eq!(
            trial_spawner_event_sound(3020, 0).map(|sound| sound.1),
            Some(0.3)
        );
        assert_eq!(
            trial_spawner_event_sound(3020, 1).map(|sound| sound.1),
            Some(1.0)
        );
        assert_eq!(trial_spawner_event_sound(3017, 0), None);
    }

    #[test]
    fn only_the_waiting_and_active_states_hum() {
        assert!(TrialSpawnerState::Active.is_capable_of_spawning());
        assert!(TrialSpawnerState::WaitingForPlayers.is_capable_of_spawning());
        assert!(!TrialSpawnerState::Cooldown.is_capable_of_spawning());
        assert!(TrialSpawnerState::ambient_sound(true).ends_with("ominous"));
    }

    #[test]
    fn a_trial_spawner_reads_its_state_from_the_block() {
        let state = |name| TrialSpawnerState::from_property(name);
        assert_eq!(state(None), TrialSpawnerState::Inactive);
        assert_eq!(state(Some("active")), TrialSpawnerState::Active);
        assert_eq!(state(Some("cooldown")).spinning_mob_speed(), None);
        assert_eq!(state(Some("active")).spinning_mob_speed(), Some(1000.0));
    }

    #[test]
    fn reloading_a_trial_spawner_keeps_its_spin_and_display_mob() {
        let mut old = TrialSpawner::from_nbt(&trial_data("zombie", 0));
        old.tick(TrialSpawnerState::Active, 0);
        old.display.entity(|| {
            LivingEntity::new(
                EntityKind::Zombie,
                Position::new(0.0, 0.0, 0.0),
                LookDirection::new(0.0, 0.0),
                Uuid::nil(),
            )
        });
        let mut reloaded = TrialSpawner::from_nbt(&trial_data("skeleton", 0));
        reloaded.keep_from(&old);
        assert_eq!(reloaded.spin_degrees(1.0), old.spin_degrees(1.0));
        assert_eq!(reloaded.display.kind, Some(EntityKind::Zombie));
    }
}
