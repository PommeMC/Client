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

#[derive(Clone)]
pub struct Spawner {
    spawn_delay: i32,
    min_spawn_delay: i32,
    required_player_range: i32,
    pub display: Option<EntityKind>,
    /// The display entity's whole compound, what `loadEntityRecursive` reads
    /// its state from.
    pub display_data: NbtCompound,
    /// `BaseSpawner.displayEntity`: built from `display_data` when first
    /// drawn, and again after each reload.
    display_entity: OnceLock<Arc<LivingEntity>>,
    spin: f64,
    o_spin: f64,
}

impl Spawner {
    pub fn from_nbt(nbt: &NbtCompound) -> Self {
        let int = |key: &str, default: i32| saved_int(nbt, key).unwrap_or(default);
        let entity = display_entity(nbt);
        Self {
            // `getShortOr` cuts it to a short.
            spawn_delay: i32::from(int("Delay", DEFAULT_SPAWN_DELAY) as i16),
            min_spawn_delay: int("MinSpawnDelay", DEFAULT_MIN_SPAWN_DELAY),
            required_player_range: int("RequiredPlayerRange", DEFAULT_REQUIRED_PLAYER_RANGE),
            display: entity.and_then(|entity| entity.string("id")?.to_str().parse().ok()),
            display_data: entity.cloned().unwrap_or_default(),
            display_entity: OnceLock::new(),
            spin: 0.0,
            o_spin: 0.0,
        }
    }

    /// `BaseSpawner.load` leaves the spin of the spawner it reloads alone.
    pub fn keep_spin(&mut self, old: &Self) {
        self.spin = old.spin;
        self.o_spin = old.o_spin;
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
            self.o_spin = self.spin;
            return false;
        }
        if self.display.is_none() {
            return false;
        }
        if self.spawn_delay > 0 {
            self.spawn_delay -= 1;
        }
        self.o_spin = self.spin;
        let step = SPIN_SPEED / (self.spawn_delay + SPIN_BASE_DELAY) as f32;
        self.spin = (self.spin + f64::from(step)) % 360.0;
        true
    }

    pub fn trigger_event(&mut self, id: u8) {
        if id == SPAWN_EVENT {
            self.spawn_delay = self.min_spawn_delay;
        }
    }

    /// `getOrCreateDisplayEntity`, with `build` making it.
    pub fn display_entity(&self, build: impl FnOnce() -> LivingEntity) -> &LivingEntity {
        self.display_entity.get_or_init(|| Arc::new(build()))
    }

    pub fn spin_degrees(&self, partial_tick: f32) -> f32 {
        (self.o_spin + (self.spin - self.o_spin) * f64::from(partial_tick)) as f32 * SPIN_TO_DEGREES
    }
}

/// `SpawnData`'s `entity` compound, or `SpawnData` itself on servers from
/// before that compound.
fn display_entity(nbt: &NbtCompound) -> Option<&NbtCompound> {
    let spawn_data = nbt.compound("SpawnData")?;
    Some(spawn_data.compound("entity").unwrap_or(spawn_data))
}

#[cfg(test)]
mod tests {
    use simdnbt::owned::NbtTag;

    use super::*;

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
            assert_eq!(spawner.display, Some(EntityKind::Zombie));
        }
        assert_eq!(Spawner::from_nbt(&NbtCompound::new()).display, None);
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
                .display_data
                .string("id")
                .map(|id| id.to_str().into_owned()),
            Some("minecraft:sheep".to_owned())
        );
        assert_eq!(
            Spawner::from_nbt(&data("minecraft:nothing", true)).display,
            None
        );
    }

    #[test]
    fn spins_faster_as_the_delay_runs_out() {
        let mut spawner = Spawner::from_nbt(&data("zombie", true));
        assert!(spawner.tick(true));
        let first = spawner.spin;
        assert_eq!(first, f64::from(1000.0_f32 / 219.0));
        for _ in 0..19 {
            spawner.tick(true);
        }
        let before = spawner.spin;
        spawner.tick(true);
        assert_eq!(spawner.spawn_delay, 0);
        assert!(spawner.spin - before > first);
        spawner.tick(true);
        assert_eq!(spawner.spawn_delay, 0);
    }

    #[test]
    fn stands_still_without_a_player_or_a_display() {
        let mut spawner = Spawner::from_nbt(&data("zombie", true));
        spawner.tick(true);
        assert!(!spawner.tick(false));
        assert_eq!(spawner.spin_degrees(0.5), spawner.spin as f32 * 10.0);
        let mut empty = Spawner::from_nbt(&NbtCompound::new());
        assert!(!empty.tick(true));
        assert_eq!(empty.spin, 0.0);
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
        assert_eq!(reloaded.display, Some(EntityKind::Skeleton));
    }
}
