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

/// A stack from its tag, `None` for an unknown or empty one. `count` is the
/// 1.21.5 key, `Count` (a byte) the one before.
pub fn stack_from_nbt(tag: &NbtCompound, enchantments: EnchantmentIds) -> Option<ItemStackData> {
    let kind: ItemKind = tag.string("id")?.to_str().parse().ok()?;
    let count = tag
        .int("count")
        .or_else(|| tag.byte("Count").map(i32::from))
        .unwrap_or(1);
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
                let rgb = value
                    .int()
                    .or_else(|| value.compound().and_then(|tag| tag.int("rgb")));
                if let Some(rgb) = rgb {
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
/// `hidden_effect` is the same map again.
fn mob_effect_details(tag: &NbtCompound) -> MobEffectDetails {
    let flag = |key, default| tag.byte(key).map_or(default, |value| value != 0);
    MobEffectDetails {
        amplifier: number(tag, "amplifier").unwrap_or(0),
        duration: number(tag, "duration").unwrap_or(0),
        ambient: flag("ambient", false),
        show_particles: flag("show_particles", true),
        show_icon: flag("show_icon", true),
        hidden_effect: tag
            .compound("hidden_effect")
            .map(|hidden| Box::new(mob_effect_details(hidden))),
    }
}

/// An integer stored as a byte, short or int, as the codecs' ranges allow.
fn number(tag: &NbtCompound, key: &str) -> Option<i32> {
    tag.int(key)
        .or_else(|| tag.byte(key).map(i32::from))
        .or_else(|| tag.short(key).map(i32::from))
}

/// `ItemEnchantments.CODEC`: a map of enchantment to level, which 1.21.4 and
/// before nest under `levels`. An enchantment the connection doesn't have is
/// left out.
fn enchantment_levels(tag: &NbtTag, enchantments: EnchantmentIds) -> Vec<(Enchantment, i32)> {
    let Some(tag) = tag.compound() else {
        return Vec::new();
    };
    let levels = tag.compound("levels").unwrap_or(tag);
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
    use pomme_registry::DataRegistry;

    use super::*;

    fn string(text: &str) -> NbtTag {
        NbtTag::String(text.into())
    }

    fn compound(entries: Vec<(&str, NbtTag)>) -> NbtCompound {
        let mut tag = NbtCompound::new();
        for (key, value) in entries {
            tag.insert(key, value);
        }
        tag
    }

    /// Only `minecraft:sharpness` is numbered, as 3.
    fn sharpness(name: &Identifier) -> Option<Enchantment> {
        (name.to_string() == "minecraft:sharpness").then(|| Enchantment::new_raw(3))
    }

    #[test]
    fn a_stack_reads_both_count_keys() {
        let modern = compound(vec![
            ("id", string("minecraft:diamond")),
            ("count", NbtTag::Int(3)),
        ]);
        let stack = stack_from_nbt(&modern, &sharpness).unwrap();
        assert_eq!((stack.kind, stack.count), (ItemKind::Diamond, 3));

        let legacy = compound(vec![
            ("id", string("minecraft:diamond")),
            ("Count", NbtTag::Byte(2)),
        ]);
        assert_eq!(stack_from_nbt(&legacy, &sharpness).unwrap().count, 2);

        let air = compound(vec![
            ("id", string("minecraft:air")),
            ("count", NbtTag::Int(1)),
        ]);
        assert!(stack_from_nbt(&air, &sharpness).is_none());
        let unknown = compound(vec![("id", string("minecraft:nothing"))]);
        assert!(stack_from_nbt(&unknown, &sharpness).is_none());
    }

    #[test]
    fn components_read_into_the_patch() {
        let components = compound(vec![
            ("minecraft:damage", NbtTag::Int(165)),
            (
                "minecraft:potion_contents",
                NbtTag::Compound(compound(vec![
                    ("potion", string("minecraft:poison")),
                    ("custom_color", NbtTag::Int(0x112233)),
                ])),
            ),
            (
                "minecraft:enchantments",
                NbtTag::Compound(compound(vec![
                    ("minecraft:sharpness", NbtTag::Int(2)),
                    ("minecraft:unknown", NbtTag::Int(1)),
                ])),
            ),
            ("minecraft:dyed_color", NbtTag::Int(0xff0000)),
        ]);
        let tag = compound(vec![
            ("id", string("minecraft:tipped_arrow")),
            ("count", NbtTag::Int(8)),
            ("components", NbtTag::Compound(components)),
        ]);
        let stack = stack_from_nbt(&tag, &sharpness).unwrap();

        assert_eq!(stack.component::<Damage>().unwrap().amount, 165);
        assert_eq!(stack.component::<DyedColor>().unwrap().rgb, 0xff0000);
        let potion = stack.component::<PotionContents>().unwrap();
        assert_eq!(potion.potion, Some(Potion::Poison));
        assert_eq!(potion.custom_color, Some(0x112233));
        let enchantments = stack.component::<Enchantments>().unwrap();
        assert_eq!(enchantments.levels, [(Enchantment::new_raw(3), 2)]);
    }

    #[test]
    fn enchantments_nest_under_levels_before_1_21_5() {
        let tag = NbtTag::Compound(compound(vec![(
            "levels",
            NbtTag::Compound(compound(vec![("minecraft:sharpness", NbtTag::Int(5))])),
        )]));
        assert_eq!(
            enchantment_levels(&tag, &sharpness),
            [(Enchantment::new_raw(3), 5)]
        );
    }

    #[test]
    fn custom_potion_effects_read_with_their_hidden_effect() {
        let hidden = compound(vec![
            ("amplifier", NbtTag::Byte(1)),
            ("duration", NbtTag::Int(40)),
        ]);
        let effect = compound(vec![
            ("id", string("minecraft:speed")),
            ("amplifier", NbtTag::Byte(2)),
            ("duration", NbtTag::Int(600)),
            ("show_particles", NbtTag::Byte(0)),
            ("hidden_effect", NbtTag::Compound(hidden)),
        ]);
        let unknown = compound(vec![("id", string("minecraft:nothing"))]);
        let contents = potion_contents(&NbtTag::Compound(compound(vec![(
            "custom_effects",
            NbtTag::List(simdnbt::owned::NbtList::Compound(vec![effect, unknown])),
        )])))
        .unwrap();

        assert_eq!(contents.custom_effects.len(), 1);
        let speed = &contents.custom_effects[0];
        assert_eq!(speed.id, MobEffect::Speed);
        assert_eq!(speed.details.amplifier, 2);
        assert_eq!(speed.details.duration, 600);
        assert!(!speed.details.show_particles && speed.details.show_icon);
        let hidden = speed.details.hidden_effect.as_ref().unwrap();
        assert_eq!((hidden.amplifier, hidden.duration), (1, 40));
        assert!(hidden.show_particles);
    }

    #[test]
    fn a_potion_is_its_name_alone_or_a_map() {
        let named = potion_contents(&string("minecraft:poison")).unwrap();
        assert_eq!(named.potion, Some(Potion::Poison));
        assert!(potion_contents(&NbtTag::Int(1)).is_none());
    }
}
