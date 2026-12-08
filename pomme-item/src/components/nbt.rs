//! A stack as its tag stores it (a block entity's saved item): `id`, `count`
//! and the `components` map in their `CODEC` forms, read into the wire-form
//! components pomme keeps. Only `damage`, `dyed_color`, `potion_contents` and
//! the two enchantment components are read.
//!
//! TODO: the other components that change how a stack is drawn or named,
//! each in its own `CODEC` form: `custom_model_data`, `item_model`, `trim`,
//! `banner_patterns`, `base_color`, `profile`, `firework_explosion`,
//! `enchantment_glint_override`, `bundle_contents`, `custom_name`, `item_name`.

use pomme_registry::Identifier;
use pomme_registry::builtin::{ItemKind, MobEffect, Potion};
use pomme_registry::data::Enchantment;
use simdnbt::owned::{NbtCompound, NbtTag};

use super::{
    Damage, DyedColor, Enchantments, MobEffectDetails, MobEffectInstance, PotionContents,
    StoredEnchantments,
};
use crate::ItemStackData;

/// An enchantment by name, which a connection's registry numbers.
pub type EnchantmentIds<'a> = &'a dyn Fn(&Identifier) -> Option<Enchantment>;

/// `ItemStack.CODEC`: a stack from its tag, `None` for an unknown or empty
/// one.
// TODO: older servers' forms aren't rewritten to this one yet (the client's
// `net/translate` changelog lists them).
pub fn stack_from_nbt(tag: &NbtCompound, enchantments: EnchantmentIds) -> Option<ItemStackData> {
    let kind: ItemKind = tag.string("id")?.to_str().parse().ok()?;
    let count = tag.int("count").unwrap_or(1);
    let mut stack = ItemStackData::new(kind, count);
    if stack.is_empty() {
        return None;
    }
    if let Some(components) = tag.compound("components") {
        read_components(&mut stack, components, enchantments);
    }
    Some(stack)
}

fn read_components(
    stack: &mut ItemStackData,
    components: &NbtCompound,
    enchantments: EnchantmentIds,
) {
    for (key, value) in components.iter() {
        let key = key.to_str();
        let key: &str = key.strip_prefix("minecraft:").unwrap_or(&key);
        let patch = &mut stack.component_patch;
        match key {
            "damage" => {
                if let Some(amount) = value.int() {
                    patch.write(&Damage { amount });
                }
            }
            "dyed_color" => {
                if let Some(rgb) = value.int() {
                    patch.write(&DyedColor { rgb });
                }
            }
            "potion_contents" => {
                if let Some(contents) = potion_contents(value) {
                    patch.write(&contents);
                }
            }
            "enchantments" => {
                patch.write(&Enchantments {
                    levels: enchantment_levels(value, enchantments),
                });
            }
            "stored_enchantments" => {
                patch.write(&StoredEnchantments {
                    levels: enchantment_levels(value, enchantments),
                });
            }
            _ => {}
        }
    }
}

/// `PotionContents.CODEC`: a potion's name alone, or a map of it, a custom
/// colour, custom effects and a custom name.
fn potion_contents(tag: &NbtTag) -> Option<PotionContents> {
    let potion = |name: &str| name.parse::<Potion>().ok();
    if let Some(name) = tag.string() {
        return Some(PotionContents {
            potion: potion(&name.to_str()),
            custom_color: None,
            custom_effects: Vec::new(),
            custom_name: None,
        });
    }
    let tag = tag.compound()?;
    Some(PotionContents {
        potion: tag.string("potion").and_then(|name| potion(&name.to_str())),
        custom_color: tag.int("custom_color"),
        custom_effects: tag
            .list("custom_effects")
            .and_then(|list| list.compounds())
            .map(|effects| effects.iter().filter_map(mob_effect_instance).collect())
            .unwrap_or_default(),
        custom_name: tag
            .string("custom_name")
            .map(|name| name.to_str().into_owned()),
    })
}

/// `MobEffectInstance.CODEC`: the effect's `id` beside its details. One this
/// version doesn't have is left out.
fn mob_effect_instance(tag: &NbtCompound) -> Option<MobEffectInstance> {
    Some(MobEffectInstance {
        id: tag.string("id")?.to_str().parse::<MobEffect>().ok()?,
        details: mob_effect_details(tag),
    })
}

/// `MobEffectInstance.Details.MAP_CODEC`, whose fields are all optional;
/// `show_icon` defaults to `show_particles` (`Details.create`), and
/// `hidden_effect` is the same map again.
fn mob_effect_details(tag: &NbtCompound) -> MobEffectDetails {
    let flag = |key| tag.byte(key).map(|value| value != 0);
    let show_particles = flag("show_particles").unwrap_or(true);
    MobEffectDetails {
        amplifier: tag
            .byte("amplifier")
            .map_or(0, |amplifier| i32::from(amplifier as u8)),
        duration: tag.int("duration").unwrap_or(0),
        ambient: flag("ambient").unwrap_or(false),
        show_particles,
        show_icon: flag("show_icon").unwrap_or(show_particles),
        hidden_effect: tag
            .compound("hidden_effect")
            .map(|hidden| Box::new(mob_effect_details(hidden))),
    }
}

/// `ItemEnchantments.CODEC`: a map of enchantment to level. An enchantment
/// the connection doesn't have is left out.
fn enchantment_levels(tag: &NbtTag, enchantments: EnchantmentIds) -> Vec<(Enchantment, i32)> {
    let Some(levels) = tag.compound() else {
        return Vec::new();
    };
    levels
        .iter()
        .filter_map(|(name, level)| {
            let enchantment = enchantments(&Identifier::new(name.to_str().as_ref()))?;
            Some((enchantment, level.int()?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use pomme_protocol::vanilla_fixtures::{case, registry_id};
    use pomme_registry::DataRegistry;

    use super::*;

    /// The enchantments by the ids the game numbered them with.
    fn enchantment(name: &Identifier) -> Option<Enchantment> {
        let id = registry_id("enchantment", &name.to_string());
        Some(Enchantment::new_raw(id))
    }

    fn sharpness() -> Enchantment {
        enchantment(&Identifier::new("minecraft:sharpness")).unwrap()
    }

    /// The stack the game saved as `saved_item/<name>`.
    fn saved(name: &str) -> ItemStackData {
        let bytes = case(&format!("saved_item/{name}"));
        let NbtTag::Compound(tag) = simdnbt::owned::read_tag(&mut Cursor::new(&bytes[..])).unwrap()
        else {
            panic!("saved_item/{name} isn't a compound");
        };
        stack_from_nbt(&tag, &enchantment).unwrap()
    }

    #[test]
    fn a_plain_stack_reads_its_item_and_count() {
        let stack = saved("plain");
        assert_eq!((stack.kind, stack.count), (ItemKind::Diamond, 3));
        assert!(stack.component_patch.is_empty());
    }

    #[test]
    fn damage_and_enchantments_read_from_the_game_s_save() {
        let stack = saved("damaged_enchanted");
        assert_eq!(stack.kind, ItemKind::IronSword);
        assert_eq!(stack.component::<Damage>().unwrap().amount, 165);
        assert_eq!(
            stack.component::<Enchantments>().unwrap().levels,
            [(sharpness(), 2)]
        );
    }

    #[test]
    fn a_dye_reads_from_the_game_s_save() {
        assert_eq!(
            saved("dyed").component::<DyedColor>().unwrap().rgb,
            0xff0000
        );
    }

    #[test]
    fn stored_enchantments_read_from_the_game_s_save() {
        assert_eq!(
            saved("enchanted_book")
                .component::<StoredEnchantments>()
                .unwrap()
                .levels,
            [(sharpness(), 5)]
        );
    }

    #[test]
    fn potion_contents_read_from_the_game_s_save() {
        let stack = saved("potion");
        assert_eq!((stack.kind, stack.count), (ItemKind::TippedArrow, 8));
        let potion = stack.component::<PotionContents>().unwrap();
        assert_eq!(potion.potion, Some(Potion::Poison));
        assert_eq!(potion.custom_color, Some(0x112233));
        assert_eq!(potion.custom_name.as_deref(), Some("custom"));
        let [speed] = &potion.custom_effects[..] else {
            panic!("one custom effect");
        };
        assert_eq!(speed.id, MobEffect::Speed);
        let details = &speed.details;
        assert_eq!((details.amplifier, details.duration), (2, 600));
        assert!(!details.ambient && !details.show_particles && !details.show_icon);
        assert!(details.hidden_effect.is_none());
    }

    /// An empty or unknown item is no stack, and an enchantment the
    /// connection doesn't number is left out.
    #[test]
    fn nothing_unknown_reads() {
        let item = |id: &str| {
            let mut tag = NbtCompound::new();
            tag.insert("id", NbtTag::String(id.into()));
            tag
        };
        assert!(stack_from_nbt(&item("minecraft:air"), &enchantment).is_none());
        assert!(stack_from_nbt(&item("minecraft:nothing"), &enchantment).is_none());
        let mut levels = NbtCompound::new();
        levels.insert("minecraft:sharpness", NbtTag::Int(1));
        levels.insert("minecraft:nothing", NbtTag::Int(1));
        let known = |name: &Identifier| (name.to_string() == "minecraft:sharpness").then(sharpness);
        assert_eq!(
            enchantment_levels(&NbtTag::Compound(levels), &known),
            [(sharpness(), 1)]
        );
    }

    /// `Details.create`: a missing `show_icon` follows `show_particles`, and
    /// `hidden_effect` is the same map again. The game always writes
    /// `show_icon`, so this is by hand.
    #[test]
    fn show_icon_defaults_to_show_particles() {
        let mut hidden = NbtCompound::new();
        hidden.insert("show_particles", NbtTag::Byte(0));
        let mut tag = NbtCompound::new();
        tag.insert("hidden_effect", NbtTag::Compound(hidden));
        let details = mob_effect_details(&tag);
        assert!(details.show_icon);
        assert!(!details.hidden_effect.unwrap().show_icon);
    }

    /// `PotionContents.CODEC`'s alternative: a potion's name alone, which the
    /// game reads but never writes.
    #[test]
    fn a_potion_can_be_its_name_alone() {
        let named = potion_contents(&NbtTag::String("minecraft:poison".into())).unwrap();
        assert_eq!(named.potion, Some(Potion::Poison));
        assert!(potion_contents(&NbtTag::Int(1)).is_none());
    }
}
