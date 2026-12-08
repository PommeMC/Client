//! Item stacks from their saved NBT, `ItemStack.OPTIONAL_CODEC`. Only 26.3's
//! layout: older servers' NBT is for the wire translation to bring up to it.

use pomme_registry::builtin::{DataComponentKind, ItemKind};
use simdnbt::owned::{NbtCompound, NbtTag};
use simdnbt::{Mutf8Str, Mutf8String};

use crate::components::{NbtComponent, nbt_component, nbt_int, parse_identifier};
use crate::hash::Names;
use crate::{ComponentPatch, ItemStack, ItemStackData};

/// `ItemStack.MAP_CODEC`'s `count` range.
pub(crate) const COUNT_RANGE: std::ops::RangeInclusive<i32> = 1..=99;

impl ItemStack {
    /// `ItemStack.OPTIONAL_CODEC`: an empty compound is the empty stack.
    /// `None` for a compound the codec rejects, or one naming an item pomme
    /// lacks. `names` numbers the server's registry entries the stack
    /// names. A component pomme doesn't read from NBT is left out.
    pub fn from_nbt(compound: &NbtCompound, names: &dyn Names) -> Option<Self> {
        if compound.is_empty() {
            return Some(Self::Empty);
        }
        current_stack(compound, names)
    }
}

/// An item by name; `None` for air, which no stack holds.
pub(crate) fn item_kind(name: &Mutf8Str) -> Option<ItemKind> {
    let kind = ItemKind::try_from(&parse_identifier(&name.to_str())?).ok()?;
    (kind != ItemKind::Air).then_some(kind)
}

pub(crate) fn current_stack(compound: &NbtCompound, names: &dyn Names) -> Option<ItemStack> {
    let kind = item_kind(compound.get("id")?.string()?)?;
    let count = match compound.get("count") {
        Some(tag) => nbt_int(tag).filter(|count| COUNT_RANGE.contains(count))?,
        None => 1,
    };
    let component_patch = match compound.get("components") {
        Some(NbtTag::Compound(components)) => patch_from_nbt(components, names)?,
        Some(_) => return None,
        None => ComponentPatch::default(),
    };
    Some(ItemStack::from(ItemStackData {
        kind,
        count,
        component_patch,
    }))
}

/// `ItemStackTemplate.CODEC`'s alternative: an item's name alone, as one.
pub(crate) fn item_only_stack(name: &Mutf8String) -> Option<ItemStack> {
    Some(ItemStack::from(ItemStackData {
        kind: item_kind(name)?,
        count: 1,
        component_patch: ComponentPatch::default(),
    }))
}

/// `DataComponentPatch.CODEC`: each component under its name, a removed one
/// under `!` and its name with an empty map.
fn patch_from_nbt(components: &NbtCompound, names: &dyn Names) -> Option<ComponentPatch> {
    let mut patch = ComponentPatch::default();
    for (key, tag) in components.iter() {
        let key = key.to_str();
        let (removed, name) = match key.strip_prefix('!') {
            Some(name) => (true, name),
            None => (false, &*key),
        };
        let kind = DataComponentKind::try_from(&parse_identifier(name)?).ok()?;
        if removed {
            if !matches!(tag, NbtTag::Compound(map) if map.is_empty()) {
                return None;
            }
            patch.remove(kind);
            continue;
        }
        match nbt_component(kind, tag, names) {
            NbtComponent::Value(bytes) => patch.set(kind, bytes),
            NbtComponent::Invalid => return None,
            NbtComponent::Unread => {}
        }
    }
    Some(patch)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use pomme_protocol::vanilla_fixtures::{case, registry_id};
    use pomme_registry::builtin::{EntityKind, MobEffect, Potion};
    use pomme_registry::data::{Enchantment, TrimMaterial, TrimPattern};
    use pomme_registry::{Holder, HolderSet, Identifier, Registry};
    use simdnbt::owned::NbtList;

    use super::*;
    use crate::components::{
        AttributeModifierDisplay, AttributeModifiers, Bees, BlockItemStateProperties,
        BlocksAttacks, BundleContents, ChargedProjectiles, Component, Consumable, ConsumeEffect,
        CustomModelData, CustomName, Damage, Dye, DyeColor, DyedColor, EnchantmentGlintOverride,
        Enchantments, EquipmentSlot, EquipmentSlotGroup, Equippable, FireworkExplosion,
        FireworkExplosionShape, Food, KineticWeapon, Lore, MinimumAttackCharge, PlayerSkinPatch,
        PotionContents, Profile, ProfileContents, ProvidesTrimMaterial, StoredEnchantments, Text,
        Tool, TooltipDisplay, Trim, UseCooldown, UseEffects,
    };
    use crate::hash::Names;

    /// A server whose registries hold one entry named below.
    struct Server;

    const SHARPNESS: u32 = 7;
    const IRON: u32 = 1;
    const COAST: u32 = 2;

    impl Names for Server {
        fn name(&self, _: &str, _: u32) -> Option<Identifier> {
            None
        }

        fn id(&self, registry: &str, name: &Identifier) -> Option<u32> {
            match (registry, name.to_string().as_str()) {
                ("enchantment", "minecraft:sharpness") => Some(SHARPNESS),
                ("trim_material", "minecraft:iron") => Some(IRON),
                ("trim_pattern", "minecraft:coast") => Some(COAST),
                _ => None,
            }
        }
    }

    fn compound(values: Vec<(&str, NbtTag)>) -> NbtCompound {
        NbtCompound::from_values(values.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    fn string(text: &str) -> NbtTag {
        NbtTag::String(text.into())
    }

    fn map(values: Vec<(&str, NbtTag)>) -> NbtTag {
        NbtTag::Compound(compound(values))
    }

    fn stack_of(item: &str, count: Option<NbtTag>, components: Vec<(&str, NbtTag)>) -> NbtCompound {
        let mut values = vec![("id", string(item)), ("components", map(components))];
        values.extend(count.map(|count| ("count", count)));
        compound(values)
    }

    fn chestplate(count: Option<NbtTag>, components: Vec<(&str, NbtTag)>) -> NbtCompound {
        stack_of("minecraft:leather_chestplate", count, components)
    }

    fn read(nbt: &NbtCompound) -> Option<ItemStack> {
        ItemStack::from_nbt(nbt, &Server)
    }

    /// The one component `nbt` sets on a chestplate, read back.
    fn component<T: Component>(key: &str, tag: NbtTag) -> Option<T> {
        read(&chestplate(None, vec![(key, tag)]))?.component()
    }

    #[test]
    fn a_stack_reads_its_item_count_and_components() {
        let nbt = chestplate(
            Some(NbtTag::Int(2)),
            vec![
                ("minecraft:dyed_color", NbtTag::Int(0xff0000)),
                ("minecraft:damage", NbtTag::Int(5)),
                ("!minecraft:lore", map(vec![])),
            ],
        );
        let stack = read(&nbt).expect("stack");
        assert_eq!(
            (stack.kind(), stack.count()),
            (ItemKind::LeatherChestplate, 2)
        );
        assert_eq!(
            stack.component::<DyedColor>(),
            Some(DyedColor { rgb: 0xff0000 })
        );
        assert_eq!(stack.component::<Damage>(), Some(Damage { amount: 5 }));
        let patch = &stack.as_present().expect("present").component_patch;
        assert!(patch.removes(DataComponentKind::Lore));
    }

    #[test]
    fn the_count_defaults_to_one_and_stays_in_range() {
        let count = |count| read(&chestplate(count, vec![])).map(|stack| stack.count());
        assert_eq!(count(None), Some(1));
        assert_eq!(count(Some(NbtTag::Int(99))), Some(99));
        assert_eq!(count(Some(NbtTag::Int(0))), None);
        assert_eq!(count(Some(NbtTag::Int(100))), None);
    }

    #[test]
    fn an_empty_compound_is_the_empty_stack_and_air_is_no_stack() {
        assert_eq!(read(&NbtCompound::new()), Some(ItemStack::Empty));
        let air = compound(vec![("id", string("minecraft:air"))]);
        assert_eq!(read(&air), None);
        let unknown = compound(vec![("id", string("minecraft:nope"))]);
        assert_eq!(read(&unknown), None);
    }

    #[test]
    fn a_component_its_codec_rejects_fails_the_stack() {
        let bad = chestplate(None, vec![("minecraft:damage", NbtTag::Int(-1))]);
        assert_eq!(read(&bad), None);
        let unknown = chestplate(None, vec![("minecraft:nope", NbtTag::Int(1))]);
        assert_eq!(read(&unknown), None);
    }

    #[test]
    fn a_component_pomme_does_not_read_is_left_out() {
        let nbt = chestplate(None, vec![("minecraft:map_id", NbtTag::Int(3))]);
        let stack = read(&nbt).expect("stack");
        assert!(
            stack
                .as_present()
                .expect("present")
                .component_patch
                .is_empty()
        );
    }

    #[test]
    fn a_text_is_a_string_or_a_component() {
        let name =
            |tag| component::<CustomName>("minecraft:custom_name", tag).map(|name| name.name);
        assert_eq!(name(string("Hi")), Some(Text::literal("Hi")));
        assert!(name(map(vec![("text", string("Hi"))])).is_some());
        assert_eq!(name(NbtTag::Int(1)), None);
    }

    #[test]
    fn enchantments_name_the_servers_entries_and_levels_from_one_to_255() {
        let sharpness = Enchantment::from_u32(SHARPNESS).expect("entry");
        let levels = |level| map(vec![("minecraft:sharpness", NbtTag::Int(level))]);
        let read = |tag| component::<Enchantments>("minecraft:enchantments", tag);
        assert_eq!(
            read(levels(5)),
            Some(Enchantments {
                levels: vec![(sharpness, 5)]
            })
        );
        assert_eq!(read(levels(0)), None);
        assert_eq!(read(levels(256)), None);
        let unknown = map(vec![("minecraft:nope", NbtTag::Int(1))]);
        assert_eq!(read(unknown), None);
    }

    #[test]
    fn a_trim_names_or_holds_its_material_and_pattern() {
        let trim = |material, pattern| {
            let trim = map(vec![("material", material), ("pattern", pattern)]);
            component::<Trim>("minecraft:trim", trim)
        };
        let named = trim(string("minecraft:iron"), string("minecraft:coast")).expect("trim");
        assert_eq!(
            named.material,
            Holder::Reference(TrimMaterial::from_u32(IRON).expect("entry"))
        );
        assert_eq!(
            named.pattern,
            Holder::Reference(TrimPattern::from_u32(COAST).expect("entry"))
        );
        let material = map(vec![
            ("palette_id", string("custom")),
            ("description", string("Custom")),
        ]);
        let direct = trim(material, string("minecraft:coast")).expect("trim");
        assert!(matches!(direct.material, Holder::Direct(_)));
        assert!(trim(string("minecraft:nope"), string("minecraft:coast")).is_none());
    }

    #[test]
    fn an_equippable_has_vanillas_defaults_for_what_it_leaves_out() {
        let equippable = map(vec![
            ("slot", string("head")),
            ("asset_id", string("minecraft:gold")),
            ("allowed_entities", string("#minecraft:skeletons")),
            ("can_be_sheared", NbtTag::Byte(1)),
        ]);
        let read = component::<Equippable>("minecraft:equippable", equippable).expect("equippable");
        assert_eq!(read.slot, EquipmentSlot::Head);
        assert_eq!(read.asset_id, Some("minecraft:gold".into()));
        assert!(read.dispensable && read.swappable && read.damage_on_hurt);
        assert!(!read.equip_on_interact && read.can_be_sheared);
        assert!(matches!(
            read.allowed_entities,
            Some(HolderSet::Named { .. })
        ));
        let one = map(vec![
            ("slot", string("chest")),
            ("allowed_entities", string("minecraft:zombie")),
        ]);
        let one = component::<Equippable>("minecraft:equippable", one).expect("equippable");
        let zombie = HolderSet::Direct {
            contents: vec![EntityKind::Zombie],
        };
        assert_eq!(one.allowed_entities, Some(zombie));
        assert!(
            component::<Equippable>("minecraft:equippable", map(vec![("slot", string("nope"))]))
                .is_none()
        );
    }

    #[test]
    fn a_profile_is_a_name_or_a_record() {
        let profile = |tag| component::<Profile>("minecraft:profile", tag);
        let named = profile(string("Notch")).expect("profile");
        let ProfileContents::Partial { name, .. } = named.contents else {
            panic!("a name is partial");
        };
        assert_eq!(name.as_deref(), Some("Notch"));
        assert!(profile(string("not a name")).is_none());
        let record = map(vec![
            ("name", string("Notch")),
            ("id", NbtTag::IntArray(vec![1, 2, 3, 4])),
            ("model", string("slim")),
            ("cape", string("minecraft:cape")),
        ]);
        let full = profile(record).expect("profile");
        let id = 1 << 96 | 2 << 64 | 3 << 32 | 4;
        assert!(matches!(full.contents, ProfileContents::Full { id: found, .. } if found == id));
        let patch = PlayerSkinPatch {
            cape: Some("minecraft:cape".into()),
            slim: Some(true),
            ..PlayerSkinPatch::default()
        };
        assert_eq!(full.skin_patch, patch);
    }

    #[test]
    fn potion_contents_is_a_potion_name_or_a_record() {
        let contents = |tag| component::<PotionContents>("minecraft:potion_contents", tag);
        let potion = Some(Potion::Swiftness);
        let named = contents(string("minecraft:swiftness")).expect("contents");
        assert_eq!(named.potion, potion);
        let record = map(vec![
            ("custom_color", NbtTag::Int(7)),
            ("custom_name", string("brew")),
            (
                "custom_effects",
                NbtTag::List(NbtList::Compound(vec![compound(vec![
                    ("id", string("minecraft:speed")),
                    ("amplifier", NbtTag::Byte(2)),
                    ("duration", NbtTag::Int(100)),
                ])])),
            ),
        ]);
        let record = contents(record).expect("contents");
        assert_eq!(
            (record.custom_color, record.custom_name.as_deref()),
            (Some(7), Some("brew"))
        );
        let effect = &record.custom_effects[0].details;
        assert_eq!(
            (effect.amplifier, effect.duration, effect.show_icon),
            (2, 100, true)
        );
        assert!(contents(string("minecraft:nope")).is_none());
    }

    #[test]
    fn custom_model_data_reads_its_colors_as_numbers_or_vectors() {
        let data = |colors| {
            let tag = map(vec![("colors", NbtTag::List(colors))]);
            component::<CustomModelData>("minecraft:custom_model_data", tag).map(|data| data.colors)
        };
        assert_eq!(data(NbtList::Int(vec![5, 6])), Some(vec![5, 6]));
        let vector = NbtList::List(vec![NbtList::Float(vec![1.0, 0.0, 0.5])]);
        assert_eq!(data(vector), Some(vec![0xffff_007f_u32 as i32]));
        assert_eq!(data(NbtList::List(vec![NbtList::Float(vec![1.0])])), None);
    }

    fn list(values: Vec<NbtCompound>) -> NbtTag {
        NbtTag::List(NbtList::Compound(values))
    }

    #[test]
    fn simple_components_read_their_codec() {
        assert_eq!(
            component::<Dye>("minecraft:dye", string("red")),
            Some(Dye {
                color: DyeColor::Red
            })
        );
        assert_eq!(component::<Dye>("minecraft:dye", string("nope")), None);
        let hidden = map(vec![
            ("hide_tooltip", NbtTag::Byte(1)),
            (
                "hidden_components",
                NbtTag::List(NbtList::String(vec![
                    "minecraft:lore".into(),
                    "minecraft:lore".into(),
                ])),
            ),
        ]);
        assert_eq!(
            component::<TooltipDisplay>("minecraft:tooltip_display", hidden),
            Some(TooltipDisplay {
                hide_tooltip: true,
                hidden_components: vec![DataComponentKind::Lore],
            })
        );
    }

    #[test]
    fn a_block_state_keeps_its_string_properties() {
        let state = map(vec![("facing", string("north")), ("lit", string("true"))]);
        let state = component::<BlockItemStateProperties>("minecraft:block_state", state);
        assert_eq!(
            state.map(|state| state.properties),
            Some(vec![
                ("facing".to_owned(), "north".to_owned()),
                ("lit".to_owned(), "true".to_owned())
            ])
        );
        let number = map(vec![("lit", NbtTag::Int(1))]);
        assert_eq!(
            component::<BlockItemStateProperties>("minecraft:block_state", number),
            None
        );
    }

    #[test]
    fn a_stack_list_reads_compounds_or_item_names() {
        let stone = stack_of("minecraft:stone", Some(NbtTag::Int(3)), vec![]);
        let contents = component::<BundleContents>("minecraft:bundle_contents", list(vec![stone]));
        let items = contents.map(|contents| contents.items).expect("bundle");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].count(), 3);
        let names = NbtTag::List(NbtList::String(vec!["minecraft:stone".into()]));
        let contents = component::<BundleContents>("minecraft:bundle_contents", names);
        assert_eq!(contents.map(|contents| contents.items[0].count()), Some(1));
        let empty = component::<ChargedProjectiles>("minecraft:charged_projectiles", list(vec![]));
        assert_eq!(empty, Some(ChargedProjectiles { items: vec![] }));
        let stone = stack_of("minecraft:stone", None, vec![]);
        let many = list(vec![stone; 1025]);
        assert_eq!(
            component::<ChargedProjectiles>("minecraft:charged_projectiles", many),
            None
        );
    }

    #[test]
    fn a_firework_explosion_and_bees_read_their_fields() {
        let explosion = map(vec![
            ("shape", string("star")),
            ("colors", NbtTag::IntArray(vec![1, 2])),
            ("has_trail", NbtTag::Byte(1)),
        ]);
        let explosion = component::<FireworkExplosion>("minecraft:firework_explosion", explosion);
        assert_eq!(
            explosion,
            Some(FireworkExplosion {
                shape: FireworkExplosionShape::Star,
                colors: vec![1, 2],
                fade_colors: vec![],
                has_trail: true,
                has_twinkle: false,
            })
        );
        let bee = compound(vec![
            (
                "entity_data",
                map(vec![
                    ("id", string("minecraft:bee")),
                    ("Age", NbtTag::Int(2)),
                ]),
            ),
            ("ticks_in_hive", NbtTag::Int(5)),
            ("min_ticks_in_hive", NbtTag::Int(7)),
        ]);
        let bees = component::<Bees>("minecraft:bees", list(vec![bee])).expect("bees");
        let bee = &bees.occupants[0];
        assert_eq!((bee.ticks_in_hive, bee.min_ticks_in_hive), (5, 7));
        assert_eq!(bee.entity, EntityKind::Bee);
    }

    #[test]
    fn food_and_use_components_check_their_ranges() {
        let food = map(vec![
            ("nutrition", NbtTag::Int(4)),
            ("saturation", NbtTag::Float(2.5)),
        ]);
        assert_eq!(
            component::<Food>("minecraft:food", food),
            Some(Food {
                nutrition: 4,
                saturation: 2.5,
                can_always_eat: false
            })
        );
        let negative = map(vec![
            ("nutrition", NbtTag::Int(-1)),
            ("saturation", NbtTag::Float(1.0)),
        ]);
        assert_eq!(component::<Food>("minecraft:food", negative), None);
        let effects = component::<UseEffects>("minecraft:use_effects", map(vec![]));
        assert_eq!(effects, Some(UseEffects::default()));
        let fast = map(vec![("speed_multiplier", NbtTag::Float(2.0))]);
        assert_eq!(component::<UseEffects>("minecraft:use_effects", fast), None);
        let cooldown = map(vec![
            ("seconds", NbtTag::Float(1.5)),
            ("cooldown_group", string("a:b")),
        ]);
        let cooldown =
            component::<UseCooldown>("minecraft:use_cooldown", cooldown).expect("cooldown");
        assert_eq!(cooldown.seconds, 1.5);
        assert_eq!(cooldown.cooldown_group, Some(Identifier::new("a:b")));
        let zero = map(vec![("seconds", NbtTag::Float(0.0))]);
        assert_eq!(
            component::<UseCooldown>("minecraft:use_cooldown", zero),
            None
        );
    }

    #[test]
    fn a_consumable_defaults_and_reads_its_effects() {
        let consumable =
            component::<Consumable>("minecraft:consumable", map(vec![])).expect("default");
        assert_eq!(consumable.consume_seconds, 1.6);
        assert!(consumable.has_consume_particles);
        assert!(consumable.on_consume_effects.is_empty());
        let clear = map(vec![("type", string("clear_all_effects"))]);
        let with = map(vec![(
            "on_consume_effects",
            list(vec![compound(vec![("type", string("clear_all_effects"))])]),
        )]);
        let _ = clear;
        let consumable = component::<Consumable>("minecraft:consumable", with).expect("effects");
        assert_eq!(
            consumable.on_consume_effects,
            vec![ConsumeEffect::ClearAllEffects]
        );
        let bad = map(vec![("consume_seconds", NbtTag::Float(-1.0))]);
        assert_eq!(component::<Consumable>("minecraft:consumable", bad), None);
    }

    #[test]
    fn combat_components_read_their_fields() {
        let tool = map(vec![
            ("rules", list(vec![])),
            ("default_mining_speed", NbtTag::Float(2.0)),
            ("damage_per_block", NbtTag::Int(3)),
        ]);
        let tool = component::<Tool>("minecraft:tool", tool).expect("tool");
        assert_eq!((tool.default_mining_speed, tool.damage_per_block), (2.0, 3));
        assert!(tool.can_destroy_blocks_in_creative);
        let charge =
            component::<MinimumAttackCharge>("minecraft:minimum_attack_charge", NbtTag::Float(0.5));
        assert_eq!(charge, Some(MinimumAttackCharge { value: 0.5 }));
        let high = NbtTag::Float(1.5);
        assert_eq!(
            component::<MinimumAttackCharge>("minecraft:minimum_attack_charge", high),
            None
        );
        let kinetic = map(vec![
            ("delay_ticks", NbtTag::Int(4)),
            ("damage_multiplier", NbtTag::Float(2.0)),
        ]);
        let kinetic =
            component::<KineticWeapon>("minecraft:kinetic_weapon", kinetic).expect("kinetic");
        assert_eq!((kinetic.delay_ticks, kinetic.damage_multiplier), (4, 2.0));
        let blocks =
            component::<BlocksAttacks>("minecraft:blocks_attacks", map(vec![])).expect("blocks");
        assert_eq!(blocks.block_delay_seconds, 0.0);
        let bad = map(vec![("block_delay_seconds", NbtTag::Float(-1.0))]);
        assert_eq!(
            component::<BlocksAttacks>("minecraft:blocks_attacks", bad),
            None
        );
    }

    #[test]
    fn attribute_modifiers_default_their_slot_and_display() {
        let modifier = |display: Option<NbtTag>| {
            let mut values = vec![
                ("type", string("minecraft:attack_damage")),
                ("id", string("minecraft:base")),
                ("amount", NbtTag::Double(2.0)),
                ("operation", string("add_value")),
            ];
            values.extend(display.map(|display| ("display", display)));
            component::<AttributeModifiers>(
                "minecraft:attribute_modifiers",
                list(vec![compound(values)]),
            )
        };
        let entry = modifier(None).expect("modifier").modifiers.remove(0);
        assert_eq!(entry.slot, EquipmentSlotGroup::Any);
        assert_eq!(entry.display, AttributeModifierDisplay::Default);
        assert_eq!(entry.modifier.amount, 2.0);
        let hidden = map(vec![("type", string("hidden"))]);
        assert_eq!(
            modifier(Some(hidden)).map(|m| m.modifiers[0].display.clone()),
            Some(AttributeModifierDisplay::Hidden)
        );
        let shown = map(vec![("type", string("override")), ("value", string("Hi"))]);
        let shown = modifier(Some(shown)).map(|m| m.modifiers[0].display.clone());
        assert_eq!(
            shown,
            Some(AttributeModifierDisplay::Override {
                text: Text::literal("Hi")
            })
        );
        let unknown = map(vec![("type", string("nope"))]);
        assert_eq!(modifier(Some(unknown)), None);
    }

    #[test]
    fn a_trim_material_provider_names_a_material() {
        let provides = component::<ProvidesTrimMaterial>(
            "minecraft:provides_trim_material",
            string("minecraft:iron"),
        );
        assert_eq!(
            provides.map(|provides| provides.value),
            Some(Holder::Reference(
                TrimMaterial::from_u32(IRON).expect("entry")
            ))
        );
    }

    /// A server numbering its entries as the game's own registries do.
    struct Game;

    impl Names for Game {
        fn name(&self, _: &str, _: u32) -> Option<Identifier> {
            None
        }

        fn id(&self, registry: &str, name: &Identifier) -> Option<u32> {
            Some(registry_id(registry, &name.to_string()))
        }
    }

    /// The stack the game saved as `saved_item/<name>`, through
    /// `ItemStack.CODEC`.
    fn saved(name: &str) -> ItemStack {
        let bytes = case(&format!("saved_item/{name}"));
        let NbtTag::Compound(tag) = simdnbt::owned::read_tag(&mut Cursor::new(&bytes[..])).unwrap()
        else {
            panic!("saved_item/{name} isn't a compound");
        };
        ItemStack::from_nbt(&tag, &Game).expect("stack")
    }

    #[test]
    fn stacks_the_game_saved_read_back() {
        let sharpness = Enchantment::from_u32(registry_id("enchantment", "minecraft:sharpness"));
        let sharpness = sharpness.expect("entry");

        let plain = saved("plain");
        assert_eq!((plain.kind(), plain.count()), (ItemKind::Diamond, 3));
        assert!(
            plain
                .as_present()
                .expect("present")
                .component_patch
                .is_empty()
        );

        let sword = saved("damaged_enchanted");
        assert_eq!(sword.component::<Damage>(), Some(Damage { amount: 165 }));
        let levels = sword.component::<Enchantments>().expect("enchantments");
        assert_eq!(levels.levels, [(sharpness, 2)]);

        let dyed = saved("dyed").component::<DyedColor>();
        assert_eq!(dyed, Some(DyedColor { rgb: 0xff0000 }));

        let book = saved("enchanted_book").component::<StoredEnchantments>();
        assert_eq!(book.expect("stored").levels, [(sharpness, 5)]);

        let arrow = saved("potion");
        assert_eq!((arrow.kind(), arrow.count()), (ItemKind::TippedArrow, 8));
        let potion = arrow.component::<PotionContents>().expect("contents");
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
    }

    /// `ListTag` wraps the elements of a list of mixed types in compounds
    /// with one empty key, which `NbtOps` takes off.
    #[test]
    fn a_mixed_list_reads_its_unwrapped_elements() {
        let wrapped = compound(vec![("", string("a"))]);
        let line = compound(vec![("text", string("b"))]);
        let lore = NbtTag::List(NbtList::Compound(vec![wrapped, line]));
        let lore = component::<Lore>("minecraft:lore", lore).expect("lore");
        assert_eq!(lore.lines.len(), 2);
        assert_eq!(lore.lines[0], Text::literal("a"));

        let diamond = compound(vec![("", string("minecraft:diamond"))]);
        let stick = compound(vec![
            ("id", string("minecraft:stick")),
            ("count", NbtTag::Int(2)),
        ]);
        let items = NbtTag::List(NbtList::Compound(vec![diamond, stick]));
        let bundle = component::<BundleContents>("minecraft:bundle_contents", items);
        let kinds: Vec<_> = bundle
            .expect("bundle")
            .items
            .iter()
            .map(ItemStack::kind)
            .collect();
        assert_eq!(kinds, [ItemKind::Diamond, ItemKind::Stick]);
    }

    #[test]
    fn an_empty_list_reads_as_one_with_no_elements() {
        let empty = || NbtTag::List(NbtList::Empty);
        let tool = component::<Tool>("minecraft:tool", map(vec![("rules", empty())]));
        assert!(tool.expect("tool").rules.is_empty());
        let consumable = map(vec![(
            "on_consume_effects",
            NbtTag::List(NbtList::Compound(vec![compound(vec![
                ("type", string("minecraft:apply_effects")),
                ("effects", empty()),
            ])])),
        )]);
        assert!(component::<Consumable>("minecraft:consumable", consumable).is_some());
    }

    /// `ExtraCodecs.UNSIGNED_BYTE`: the amplifier is a byte, read unsigned.
    #[test]
    fn an_effect_amplifier_is_an_unsigned_byte() {
        let amplifier = |tag| {
            let effect = compound(vec![("id", string("minecraft:speed")), ("amplifier", tag)]);
            let contents = map(vec![(
                "custom_effects",
                NbtTag::List(NbtList::Compound(vec![effect])),
            )]);
            let contents = component::<PotionContents>("minecraft:potion_contents", contents)?;
            Some(contents.custom_effects[0].details.amplifier)
        };
        assert_eq!(amplifier(NbtTag::Byte(-1)), Some(255));
        assert_eq!(amplifier(NbtTag::Int(300)), Some(44));
        assert_eq!(amplifier(NbtTag::Byte(3)), Some(3));
    }

    /// `NbtOps` reads a boolean from any number, true unless zero.
    #[test]
    fn a_boolean_is_any_number_not_zero() {
        let glint = |tag| {
            component::<EnchantmentGlintOverride>("minecraft:enchantment_glint_override", tag)
        };
        assert_eq!(
            glint(NbtTag::Double(0.5)),
            Some(EnchantmentGlintOverride { glint: true })
        );
        assert_eq!(
            glint(NbtTag::Int(256)),
            Some(EnchantmentGlintOverride { glint: true })
        );
        assert_eq!(
            glint(NbtTag::Byte(0)),
            Some(EnchantmentGlintOverride { glint: false })
        );
    }

    /// `ExtraCodecs.RGB_COLOR_CODEC`: a number or three channels.
    #[test]
    fn a_colour_is_a_number_or_three_channels() {
        let dyed = |tag| component::<DyedColor>("minecraft:dyed_color", tag).map(|dye| dye.rgb);
        let channels = NbtTag::List(NbtList::Float(vec![1.0, 0.0, 0.5]));
        assert_eq!(dyed(channels), Some(0xffff007f_u32 as i32));
        assert_eq!(dyed(NbtTag::Int(7)), Some(7));
        let past_one = NbtTag::List(NbtList::Float(vec![0.0, 1.5, 0.0]));
        assert_eq!(dyed(past_one), Some(0xff007e00_u32 as i32));
        let below_zero = NbtTag::List(NbtList::Float(vec![0.0, 0.0, -0.1]));
        assert_eq!(dyed(below_zero), Some(0xff0000e6_u32 as i32));
        assert_eq!(dyed(NbtTag::List(NbtList::Float(vec![1.0]))), None);
        assert_eq!(dyed(map(vec![("rgb", NbtTag::Int(7))])), None);
    }

    /// `ExtraCodecs.POSITIVE_FLOAT` stops at `Float.MAX_VALUE`.
    #[test]
    fn a_positive_float_is_finite() {
        let cooldown = |seconds| {
            let tag = map(vec![("seconds", NbtTag::Float(seconds))]);
            component::<UseCooldown>("minecraft:use_cooldown", tag)
        };
        assert!(cooldown(1.0).is_some());
        assert!(cooldown(f32::INFINITY).is_none());
        assert!(cooldown(f32::NAN).is_none());
    }

    /// `Float.compareTo` puts -0.0 below 0.0, so a range from zero leaves it
    /// out.
    #[test]
    fn a_range_from_zero_leaves_out_minus_zero() {
        let consumable = |seconds| {
            let tag = map(vec![("consume_seconds", NbtTag::Float(seconds))]);
            component::<Consumable>("minecraft:consumable", tag)
        };
        assert!(consumable(0.0).is_some());
        assert!(consumable(-0.0).is_none());
        let charge = |value| {
            component::<MinimumAttackCharge>(
                "minecraft:minimum_attack_charge",
                NbtTag::Float(value),
            )
        };
        assert!(charge(1.0).is_some());
        assert!(charge(-0.0).is_none());
    }

    /// `ExtraCodecs.PROPERTY_MAP`: at most 16 properties, each within its
    /// lengths.
    #[test]
    fn profile_properties_keep_to_their_limits() {
        let profile = |properties: Vec<NbtCompound>| {
            let tag = map(vec![(
                "properties",
                NbtTag::List(NbtList::Compound(properties)),
            )]);
            component::<Profile>("minecraft:profile", tag)
        };
        let property =
            |value: &str| compound(vec![("name", string("textures")), ("value", string(value))]);
        assert!(profile(vec![property("x"); 16]).is_some());
        assert!(profile(vec![property("x"); 17]).is_none());
        assert!(profile(vec![property(&"x".repeat(32768))]).is_none());
    }
}
