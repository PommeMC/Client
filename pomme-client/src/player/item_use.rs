//! What using a stack looks like and how long it takes: vanilla
//! `Item.getUseAnimation` and `getUseDuration`, with the item classes that
//! override them.

use pomme_item::ItemStackData;
use pomme_item::components::{
    BlocksAttacks, Consumable, Enchantments, ItemUseAnimation, KineticWeapon,
};
use pomme_protocol::codec::Reader;
use pomme_registry::DataRegistry;
use pomme_registry::builtin::{DataComponentKind, ItemKind};
use simdnbt::owned::{NbtCompound, NbtTag};

use crate::audio::SoundRef;
use crate::net::ENCHANTMENT_REGISTRY;
use crate::net::registry_holder::RegistryHolder;
use crate::ui::bundle::is_bundle;

/// The duration of a use that lasts as long as the button is held.
pub const HELD_USE_DURATION: i32 = 72000;
pub const BRUSH_USE_DURATION: i32 = 200;
pub const BUNDLE_USE_DURATION: i32 = 200;
pub const SPYGLASS_USE_DURATION: i32 = 1200;
/// `CrossbowItem`'s charge time in seconds before enchantments.
const CROSSBOW_CHARGE_SECONDS: f32 = 1.25;
const CONSUME_EFFECTS_START_FRACTION: f32 = 0.21875;
const CONSUME_EFFECTS_INTERVAL: i32 = 4;
const INSTRUMENT_REGISTRY: &str = "minecraft:instrument";

/// Vanilla `Consumable.shouldEmitParticlesAndSounds`: nothing during the
/// first ~22% of the use, then a burst every 4 ticks.
pub fn emits_consume_effects(duration: i32, remaining: i32) -> bool {
    let wait = (duration as f32 * CONSUME_EFFECTS_START_FRACTION) as i32;
    duration - remaining > wait && remaining % CONSUME_EFFECTS_INTERVAL == 0
}

pub fn use_animation(stack: &ItemStackData) -> ItemUseAnimation {
    match stack.kind {
        ItemKind::Bow => ItemUseAnimation::Bow,
        ItemKind::Trident => ItemUseAnimation::Trident,
        ItemKind::Crossbow => ItemUseAnimation::Crossbow,
        ItemKind::Spyglass => ItemUseAnimation::Spyglass,
        ItemKind::GoatHorn => ItemUseAnimation::TootHorn,
        ItemKind::Brush => ItemUseAnimation::Brush,
        _ if is_bundle(stack) => ItemUseAnimation::Bundle,
        _ => {
            if let Some(consumable) = stack.component::<Consumable>() {
                consumable.animation
            } else if stack.component::<BlocksAttacks>().is_some() {
                ItemUseAnimation::Block
            } else if stack.component::<KineticWeapon>().is_some() {
                ItemUseAnimation::Spear
            } else {
                ItemUseAnimation::None
            }
        }
    }
}

pub fn use_duration(stack: &ItemStackData, registries: &RegistryHolder) -> i32 {
    match stack.kind {
        ItemKind::Bow | ItemKind::Trident | ItemKind::Crossbow => HELD_USE_DURATION,
        ItemKind::Spyglass => SPYGLASS_USE_DURATION,
        ItemKind::GoatHorn => instrument_duration(stack, registries).unwrap_or(0),
        ItemKind::Brush => BRUSH_USE_DURATION,
        _ if is_bundle(stack) => BUNDLE_USE_DURATION,
        _ => {
            if let Some(consumable) = stack.component::<Consumable>() {
                (consumable.consume_seconds * 20.0) as i32
            } else if stack.component::<BlocksAttacks>().is_some()
                || stack.component::<KineticWeapon>().is_some()
            {
                HELD_USE_DURATION
            } else {
                0
            }
        }
    }
}

/// The registry entry of a goat horn's instrument.
// TODO: an instrument sent in place of its id (`ByteBufCodecs.holder`'s 0).
fn instrument<'a>(
    stack: &ItemStackData,
    registries: &'a RegistryHolder,
) -> Option<&'a NbtCompound> {
    let bytes = stack.component_bytes(DataComponentKind::Instrument)?;
    let id = Reader::new(bytes).varint().ok()?.checked_sub(1)?;
    let (_, data) = registries.entry(&INSTRUMENT_REGISTRY.into(), id)?;
    Some(data)
}

fn instrument_duration(stack: &ItemStackData, registries: &RegistryHolder) -> Option<i32> {
    Some(instrument_use(stack, registries)?.duration)
}

/// What blowing a goat horn does.
#[derive(Debug)]
pub struct InstrumentUse {
    pub sound: SoundRef,
    pub volume: f32,
    pub duration: i32,
}

pub fn instrument_use(stack: &ItemStackData, registries: &RegistryHolder) -> Option<InstrumentUse> {
    let data = instrument(stack, registries)?;
    let sound = data.get("sound_event")?;
    let sound = match sound {
        NbtTag::Compound(event) => event.string("sound_id")?.to_string(),
        other => other.string()?.to_string(),
    };
    Some(InstrumentUse {
        sound: SoundRef::from_id(&sound),
        volume: data.float("range")? / 16.0,
        duration: (data.float("use_duration")? * 20.0).floor() as i32,
    })
}

/// Vanilla `CrossbowItem.getChargeDuration`.
pub fn crossbow_charge_duration(stack: &ItemStackData, registries: &RegistryHolder) -> i32 {
    let seconds = enchantment_value(
        stack,
        "minecraft:crossbow_charge_time",
        CROSSBOW_CHARGE_SECONDS,
        registries,
    );
    (seconds.max(0.0) * 20.0).floor() as i32
}

/// Vanilla `getTridentSpinAttackStrength`.
pub fn spin_attack_strength(stack: &ItemStackData, registries: &RegistryHolder) -> f32 {
    enchantment_value(
        stack,
        "minecraft:trident_spin_attack_strength",
        0.0,
        registries,
    )
}

/// Vanilla `EnchantmentHelper.runIterationOnItem` over one of the value
/// effect components.
// TODO: conditions, and the value effects other than add, set and multiply.
fn enchantment_value(
    stack: &ItemStackData,
    component: &str,
    base: f32,
    registries: &RegistryHolder,
) -> f32 {
    let Some(enchantments) = stack.component::<Enchantments>() else {
        return base;
    };
    let registry = ENCHANTMENT_REGISTRY.into();
    enchantments
        .levels
        .iter()
        .filter_map(|(enchantment, level)| {
            let (_, data) = registries.entry(&registry, enchantment.protocol_id())?;
            let effect = data.compound("effects")?.compound(component)?;
            Some((effect, *level))
        })
        .fold(base, |value, (effect, level)| {
            apply_value_effect(value, effect, level)
        })
}

fn apply_value_effect(value: f32, effect: &NbtCompound, level: i32) -> f32 {
    let amount = |key: &str| level_based_value(effect.get(key)?, level);
    match effect.string("type").map(|t| t.to_string()).as_deref() {
        Some("minecraft:add") => value + amount("value").unwrap_or(0.0),
        Some("minecraft:set") => amount("value").unwrap_or(value),
        Some("minecraft:multiply") => value * amount("factor").unwrap_or(1.0),
        _ => value,
    }
}

/// Vanilla `LevelBasedValue`: a number, or `linear`.
// TODO: clamped, fraction, levels_squared and lookup.
fn level_based_value(tag: &NbtTag, level: i32) -> Option<f32> {
    match tag {
        NbtTag::Compound(value) => {
            let base = value.float("base")?;
            Some(base + value.float("per_level_above_first")? * (level - 1) as f32)
        }
        NbtTag::Float(number) => Some(*number),
        NbtTag::Double(number) => Some(*number as f32),
        NbtTag::Int(number) => Some(*number as f32),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consume_effects_wait_then_repeat_every_four_ticks() {
        let emitted: Vec<i32> = (0..=32)
            .filter(|used| emits_consume_effects(32, 32 - used))
            .collect();
        assert_eq!(emitted, [8, 12, 16, 20, 24, 28, 32]);
    }
}
