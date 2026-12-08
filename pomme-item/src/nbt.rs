//! Item stacks from their saved NBT: `ItemStack.OPTIONAL_CODEC`, and the
//! layout before 1.20.5 that the data fixers turned into it.

use pomme_registry::builtin::{DataComponentKind, ItemKind};
use simdnbt::owned::{NbtCompound, NbtTag};
use simdnbt::{Mutf8Str, Mutf8String};

use crate::components::{NbtComponent, nbt_component, nbt_int, parse_identifier};
use crate::hash::Names;
use crate::legacy_nbt::legacy_stack;
use crate::{ComponentPatch, ItemStack, ItemStackData};

/// First protocol with item components (1.20.5).
const COMPONENTS_PROTOCOL: i32 = 766;
/// First protocol that saves text components as NBT, not as JSON strings
/// (1.21.5).
const NBT_TEXT_PROTOCOL: i32 = 770;
/// `ItemStack.MAP_CODEC`'s `count` range.
pub(crate) const COUNT_RANGE: std::ops::RangeInclusive<i32> = 1..=99;

/// How a version saves an item stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemNbtFormat {
    /// Before 1.20.5: `id`, a byte `Count` and a `tag` compound, its
    /// texts JSON strings.
    Legacy,
    /// 1.20.5 to 1.21.4: `id`, `count` and `components`, texts still JSON
    /// strings.
    JsonText,
    /// 1.21.5 on: texts are NBT.
    Current,
}

impl ItemNbtFormat {
    pub fn for_protocol(protocol: i32) -> Self {
        if protocol < COMPONENTS_PROTOCOL {
            Self::Legacy
        } else if protocol < NBT_TEXT_PROTOCOL {
            Self::JsonText
        } else {
            Self::Current
        }
    }
}

/// What reading a stack's NBT needs: the layout it was saved in, and the
/// registries of the server it came from, for the entries it names.
#[derive(Clone, Copy)]
pub struct ItemNbtContext<'a> {
    pub format: ItemNbtFormat,
    pub names: &'a dyn Names,
}

impl ItemStack {
    /// `ItemStack.OPTIONAL_CODEC`: an empty compound is the empty stack.
    /// `None` for a compound the codec rejects, or one naming an item pomme
    /// lacks. A component pomme doesn't read from NBT is left out, as is any
    /// other data a stack held before 1.20.5.
    pub fn from_nbt(compound: &NbtCompound, ctx: &ItemNbtContext) -> Option<Self> {
        match ctx.format {
            ItemNbtFormat::Legacy => Some(legacy_stack(compound, ctx)),
            _ if compound.is_empty() => Some(Self::Empty),
            _ => current_stack(compound, ctx),
        }
    }
}

/// An item by name; `None` for air, which no stack holds.
pub(crate) fn item_kind(name: &Mutf8Str) -> Option<ItemKind> {
    let kind = ItemKind::try_from(&parse_identifier(&name.to_str())?).ok()?;
    (kind != ItemKind::Air).then_some(kind)
}

pub(crate) fn current_stack(compound: &NbtCompound, ctx: &ItemNbtContext) -> Option<ItemStack> {
    let kind = item_kind(compound.get("id")?.string()?)?;
    let count = match compound.get("count") {
        Some(tag) => nbt_int(tag).filter(|count| COUNT_RANGE.contains(count))?,
        None => 1,
    };
    let component_patch = match compound.get("components") {
        Some(NbtTag::Compound(components)) => patch_from_nbt(components, ctx)?,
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
fn patch_from_nbt(components: &NbtCompound, ctx: &ItemNbtContext) -> Option<ComponentPatch> {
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
        match nbt_component(kind, tag, ctx) {
            NbtComponent::Value(bytes) => patch.set(kind, bytes),
            NbtComponent::Invalid => return None,
            NbtComponent::Unread => {}
        }
    }
    Some(patch)
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::{EntityKind, Potion};
    use pomme_registry::data::{Enchantment, TrimMaterial, TrimPattern};
    use pomme_registry::{Holder, HolderSet, Identifier, Registry};
    use simdnbt::Mutf8String;
    use simdnbt::owned::NbtList;

    use super::*;
    use crate::components::{
        AttributeModifierDisplay, AttributeModifierOperation, AttributeModifiers, Bees,
        BlockItemStateProperties, BlocksAttacks, BundleContents, ChargedProjectiles, Component,
        Consumable, ConsumeEffect, CustomData, CustomModelData, CustomName, Damage, Dye, DyeColor,
        DyedColor, EnchantmentGlintOverride, Enchantments, EquipmentSlot, EquipmentSlotGroup,
        Equippable, FireworkExplosion, FireworkExplosionShape, Food, ItemName, KineticWeapon, Lore,
        MinimumAttackCharge, PlayerSkinPatch, PotionContents, Profile, ProfileContents,
        ProvidesTrimMaterial, Text, Tool, TooltipDisplay, Trim, Unbreakable, UseCooldown,
        UseEffects, nbt_builtin,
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

    fn context(format: ItemNbtFormat) -> ItemNbtContext<'static> {
        ItemNbtContext {
            format,
            names: &Server,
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

    fn text(json: &str) -> Text {
        let json = Mutf8String::from(json);
        Text::from_string(&json, ItemNbtFormat::JsonText).expect("text")
    }

    fn stack_of(item: &str, count: Option<NbtTag>, components: Vec<(&str, NbtTag)>) -> NbtCompound {
        let mut values = vec![("id", string(item)), ("components", map(components))];
        values.extend(count.map(|count| ("count", count)));
        compound(values)
    }

    fn chestplate(count: Option<NbtTag>, components: Vec<(&str, NbtTag)>) -> NbtCompound {
        stack_of("minecraft:leather_chestplate", count, components)
    }

    fn read(nbt: &NbtCompound, format: ItemNbtFormat) -> Option<ItemStack> {
        ItemStack::from_nbt(nbt, &context(format))
    }

    /// The one component `nbt` sets on a chestplate, read back.
    fn component<T: Component>(key: &str, tag: NbtTag) -> Option<T> {
        read(&chestplate(None, vec![(key, tag)]), ItemNbtFormat::Current)?.component()
    }

    #[test]
    fn a_protocol_picks_the_layout_its_version_saves() {
        assert_eq!(ItemNbtFormat::for_protocol(765), ItemNbtFormat::Legacy);
        assert_eq!(ItemNbtFormat::for_protocol(766), ItemNbtFormat::JsonText);
        assert_eq!(ItemNbtFormat::for_protocol(769), ItemNbtFormat::JsonText);
        assert_eq!(ItemNbtFormat::for_protocol(770), ItemNbtFormat::Current);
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
        let stack = read(&nbt, ItemNbtFormat::Current).expect("stack");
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
        let count = |count| {
            read(&chestplate(count, vec![]), ItemNbtFormat::Current).map(|stack| stack.count())
        };
        assert_eq!(count(None), Some(1));
        assert_eq!(count(Some(NbtTag::Int(99))), Some(99));
        assert_eq!(count(Some(NbtTag::Int(0))), None);
        assert_eq!(count(Some(NbtTag::Int(100))), None);
    }

    #[test]
    fn an_empty_compound_is_the_empty_stack_and_air_is_no_stack() {
        let current = ItemNbtFormat::Current;
        assert_eq!(read(&NbtCompound::new(), current), Some(ItemStack::Empty));
        let air = compound(vec![("id", string("minecraft:air"))]);
        assert_eq!(read(&air, current), None);
        let unknown = compound(vec![("id", string("minecraft:nope"))]);
        assert_eq!(read(&unknown, current), None);
    }

    #[test]
    fn a_component_its_codec_rejects_fails_the_stack() {
        let current = ItemNbtFormat::Current;
        let bad = chestplate(None, vec![("minecraft:damage", NbtTag::Int(-1))]);
        assert_eq!(read(&bad, current), None);
        let unknown = chestplate(None, vec![("minecraft:nope", NbtTag::Int(1))]);
        assert_eq!(read(&unknown, current), None);
    }

    #[test]
    fn a_component_pomme_does_not_read_is_left_out() {
        let nbt = chestplate(None, vec![("minecraft:map_id", NbtTag::Int(3))]);
        let stack = read(&nbt, ItemNbtFormat::Current).expect("stack");
        assert!(
            stack
                .as_present()
                .expect("present")
                .component_patch
                .is_empty()
        );
    }

    #[test]
    fn a_text_is_nbt_now_and_a_json_string_before() {
        let name = |format, tag| {
            let nbt = chestplate(None, vec![("minecraft:custom_name", tag)]);
            read(&nbt, format)
                .and_then(|stack| stack.component::<CustomName>())
                .map(|name| name.name)
        };
        let json = string(r#"{"text":"Hi"}"#);
        assert_eq!(
            name(ItemNbtFormat::JsonText, json),
            Some(text(r#"{"text":"Hi"}"#))
        );
        assert_eq!(name(ItemNbtFormat::JsonText, NbtTag::Int(1)), None);
        assert_eq!(
            name(ItemNbtFormat::Current, string("Hi")),
            Some(Text::literal("Hi"))
        );
        let nbt = map(vec![("text", string("Hi"))]);
        assert!(name(ItemNbtFormat::Current, nbt).is_some());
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
    fn enchantments_sit_under_levels_before_1_21_5() {
        let sharpness = Enchantment::from_u32(SHARPNESS).expect("entry");
        let levels = map(vec![
            ("levels", map(vec![("minecraft:sharpness", NbtTag::Int(2))])),
            ("show_in_tooltip", NbtTag::Byte(0)),
        ]);
        let nbt = chestplate(None, vec![("minecraft:enchantments", levels)]);
        let stack = read(&nbt, ItemNbtFormat::JsonText).expect("stack");
        let expected = Enchantments {
            levels: vec![(sharpness, 2)],
        };
        assert_eq!(stack.component::<Enchantments>(), Some(expected));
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
        let potion = nbt_builtin::<Potion>("minecraft:swiftness");
        assert!(potion.is_some());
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

    #[test]
    fn a_stack_before_1_20_5_reads_its_tag_as_components() {
        let sharpness = Enchantment::from_u32(SHARPNESS).expect("entry");
        let lore = NbtList::String(vec![r#"{"text":"a"}"#.into(), "not json".into()]);
        let display = compound(vec![
            ("color", NbtTag::Int(255)),
            ("Name", string(r#"{"text":"x"}"#)),
            ("Lore", NbtTag::List(lore)),
            ("LocName", string("item.test")),
            ("Mine", NbtTag::Byte(2)),
        ]);
        let enchantment = compound(vec![
            ("id", string("minecraft:sharpness")),
            ("lvl", NbtTag::Short(4)),
        ]);
        let tag = compound(vec![
            ("Damage", NbtTag::Int(3)),
            ("Unbreakable", NbtTag::Byte(1)),
            ("display", NbtTag::Compound(display)),
            (
                "Enchantments",
                NbtTag::List(NbtList::Compound(vec![enchantment])),
            ),
            ("Mine", NbtTag::Byte(1)),
        ]);
        let nbt = compound(vec![
            ("id", string("minecraft:leather_chestplate")),
            ("Count", NbtTag::Byte(4)),
            ("tag", NbtTag::Compound(tag)),
        ]);
        let stack = read(&nbt, ItemNbtFormat::Legacy).expect("stack");
        assert_eq!(
            (stack.kind(), stack.count()),
            (ItemKind::LeatherChestplate, 4)
        );
        assert_eq!(stack.component::<Damage>(), Some(Damage { amount: 3 }));
        assert_eq!(stack.component::<Unbreakable>(), Some(Unbreakable));
        assert_eq!(stack.component::<DyedColor>(), Some(DyedColor { rgb: 255 }));
        assert_eq!(
            stack.component::<CustomName>().map(|name| name.name),
            Some(text(r#"{"text":"x"}"#))
        );
        assert_eq!(
            stack.component::<Lore>().map(|lore| lore.lines),
            Some(vec![text(r#"{"text":"a"}"#)])
        );
        assert_eq!(
            stack.component::<ItemName>().map(|name| name.name),
            Some(Text::translatable("item.test"))
        );
        assert_eq!(
            stack.component::<Enchantments>(),
            Some(Enchantments {
                levels: vec![(sharpness, 4)]
            })
        );
        let custom = stack
            .component::<CustomData>()
            .and_then(|data| data.nbt.compound());
        let kept = compound(vec![
            ("display", map(vec![("Mine", NbtTag::Byte(2))])),
            ("Mine", NbtTag::Byte(1)),
        ]);
        assert_eq!(custom, Some(kept));
    }

    #[test]
    fn legacy_tags_without_a_component_stay_in_custom_data() {
        let entity = map(vec![("id", string("minecraft:pig"))]);
        let stack = legacy(
            "minecraft:pig_spawn_egg",
            vec![
                ("EntityTag", entity.clone()),
                ("RepairCost", NbtTag::Int(3)),
            ],
        );
        let custom = stack
            .component::<CustomData>()
            .and_then(|data| data.nbt.compound());
        let kept = compound(vec![("EntityTag", entity), ("RepairCost", NbtTag::Int(3))]);
        assert_eq!(custom, Some(kept));
        let book = legacy(
            "minecraft:writable_book",
            vec![("pages", NbtTag::List(NbtList::String(vec!["a".into()])))],
        );
        assert!(book.component::<CustomData>().is_some());
    }

    #[test]
    fn a_legacy_enchantment_list_with_no_level_left_only_makes_the_stack_shine() {
        let none = compound(vec![
            ("id", string("minecraft:sharpness")),
            ("lvl", NbtTag::Short(0)),
        ]);
        let tag = compound(vec![(
            "Enchantments",
            NbtTag::List(NbtList::Compound(vec![none])),
        )]);
        let nbt = compound(vec![
            ("id", string("minecraft:stone")),
            ("Count", NbtTag::Byte(1)),
            ("tag", NbtTag::Compound(tag)),
        ]);
        let stack = read(&nbt, ItemNbtFormat::Legacy).expect("stack");
        assert_eq!(
            stack.component::<EnchantmentGlintOverride>(),
            Some(EnchantmentGlintOverride { glint: true })
        );
        let patch = &stack.as_present().expect("present").component_patch;
        assert!(!patch.has(DataComponentKind::Enchantments));
        assert_eq!(stack.component::<CustomData>(), None);
    }

    #[test]
    fn a_legacy_head_potion_and_trim_become_their_components() {
        let owner = compound(vec![
            ("Name", string("Notch")),
            ("Id", NbtTag::IntArray(vec![0, 0, 0, 9])),
        ]);
        let head = compound(vec![
            ("id", string("minecraft:player_head")),
            ("Count", NbtTag::Byte(1)),
            ("tag", map(vec![("SkullOwner", NbtTag::Compound(owner))])),
        ]);
        let head = read(&head, ItemNbtFormat::Legacy).expect("stack");
        let profile = head.component::<Profile>().expect("profile");
        assert!(matches!(
            profile.contents,
            ProfileContents::Full { id: 9, .. }
        ));

        let potion = compound(vec![
            ("id", string("minecraft:potion")),
            ("Count", NbtTag::Byte(1)),
            (
                "tag",
                map(vec![
                    ("Potion", string("minecraft:swiftness")),
                    ("CustomPotionColor", NbtTag::Int(3)),
                ]),
            ),
        ]);
        let potion = read(&potion, ItemNbtFormat::Legacy).expect("stack");
        let contents = potion.component::<PotionContents>().expect("potion");
        assert_eq!(
            (contents.potion.is_some(), contents.custom_color),
            (true, Some(3))
        );
        assert_eq!(potion.component::<CustomData>(), None);

        let trim = map(vec![
            ("material", string("minecraft:iron")),
            ("pattern", string("minecraft:coast")),
        ]);
        let armor = compound(vec![
            ("id", string("minecraft:iron_helmet")),
            ("Count", NbtTag::Byte(1)),
            ("tag", map(vec![("Trim", trim)])),
        ]);
        let armor = read(&armor, ItemNbtFormat::Legacy).expect("stack");
        assert!(armor.component::<Trim>().is_some());
    }

    #[test]
    fn a_legacy_stack_with_no_item_or_count_is_empty() {
        let no_count = compound(vec![("id", string("minecraft:stone"))]);
        assert_eq!(
            read(&no_count, ItemNbtFormat::Legacy),
            Some(ItemStack::Empty)
        );
        let no_item = compound(vec![("Count", NbtTag::Byte(1))]);
        assert_eq!(
            read(&no_item, ItemNbtFormat::Legacy),
            Some(ItemStack::Empty)
        );
    }

    fn legacy(item: &str, tag: Vec<(&str, NbtTag)>) -> ItemStack {
        let stack = compound(vec![
            ("id", string(item)),
            ("Count", NbtTag::Byte(1)),
            ("tag", map(tag)),
        ]);
        read(&stack, ItemNbtFormat::Legacy).expect("stack")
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

    #[test]
    fn hide_flags_become_a_tooltip_display() {
        let enchantment = compound(vec![
            ("id", string("minecraft:sharpness")),
            ("lvl", NbtTag::Short(1)),
        ]);
        let stack = legacy(
            "minecraft:iron_sword",
            vec![
                ("HideFlags", NbtTag::Int(1 | 4 | 64)),
                ("Unbreakable", NbtTag::Byte(1)),
                ("Enchantments", list(vec![enchantment])),
            ],
        );
        let display = stack.component::<TooltipDisplay>().expect("display");
        assert!(!display.hide_tooltip);
        let mut hidden = display.hidden_components;
        hidden.sort_by_key(|kind| *kind as u32);
        let mut expected = vec![
            DataComponentKind::Unbreakable,
            DataComponentKind::Enchantments,
            DataComponentKind::DyedColor,
        ];
        expected.sort_by_key(|kind| *kind as u32);
        assert_eq!(hidden, expected);
        assert_eq!(
            stack.component::<DyedColor>(),
            Some(DyedColor { rgb: 10_511_680 })
        );
        let plain = legacy(
            "minecraft:iron_sword",
            vec![("Unbreakable", NbtTag::Byte(1))],
        );
        let patch = &plain.as_present().expect("present").component_patch;
        assert!(!patch.has(DataComponentKind::TooltipDisplay));
    }

    #[test]
    fn a_legacy_block_state_tag_turns_numbers_into_text() {
        let state = map(vec![
            ("facing", string("north")),
            ("lit", NbtTag::Byte(1)),
            ("age", NbtTag::Byte(3)),
        ]);
        let stack = legacy("minecraft:furnace", vec![("BlockStateTag", state)]);
        let state = stack
            .component::<BlockItemStateProperties>()
            .expect("state");
        let get = |key: &str| {
            state
                .properties
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(get("facing"), Some("north"));
        assert_eq!(get("lit"), Some("true"));
        assert_eq!(get("age"), Some("3"));
    }

    #[test]
    fn legacy_crossbows_bundles_and_stars_move_their_tags() {
        let arrow = compound(vec![
            ("id", string("minecraft:arrow")),
            ("Count", NbtTag::Byte(1)),
        ]);
        let crossbow = legacy(
            "minecraft:crossbow",
            vec![
                ("ChargedProjectiles", list(vec![arrow.clone()])),
                ("Charged", NbtTag::Byte(1)),
            ],
        );
        assert_eq!(
            crossbow
                .component::<ChargedProjectiles>()
                .map(|c| c.items.len()),
            Some(1)
        );
        assert_eq!(crossbow.component::<CustomData>(), None);
        let bundle = legacy("minecraft:bundle", vec![("Items", list(vec![arrow]))]);
        assert_eq!(
            bundle.component::<BundleContents>().map(|c| c.items.len()),
            Some(1)
        );
        let explosion = map(vec![
            ("Type", NbtTag::Byte(4)),
            ("Colors", NbtTag::IntArray(vec![5])),
            ("Flicker", NbtTag::Byte(1)),
        ]);
        let star = legacy("minecraft:firework_star", vec![("Explosion", explosion)]);
        let explosion = star.component::<FireworkExplosion>().expect("explosion");
        assert_eq!(explosion.shape, FireworkExplosionShape::Burst);
        assert_eq!(explosion.colors, vec![5]);
        assert!(explosion.has_twinkle && !explosion.has_trail);
        assert_eq!(star.component::<CustomData>(), None);
    }

    #[test]
    fn legacy_attribute_modifiers_get_the_id_of_their_uuid() {
        let uuid = |parts: [i32; 4]| NbtTag::IntArray(parts.to_vec());
        let modifier = |uuid, name: &str| {
            compound(vec![
                ("AttributeName", string("minecraft:generic.attack_damage")),
                ("Name", string(name)),
                ("Amount", NbtTag::Double(1.5)),
                ("Operation", NbtTag::Int(1)),
                ("Slot", string("mainhand")),
                ("UUID", uuid),
            ])
        };
        let base = uuid([
            0xCB3F55D3u32 as i32,
            0x645C4F38,
            0xA4979C13u32 as i32,
            0xA33DB5CFu32 as i32,
        ]);
        let other = uuid([-1, 0, 0, 1]);
        let stack = legacy(
            "minecraft:iron_sword",
            vec![(
                "AttributeModifiers",
                list(vec![modifier(base, "x"), modifier(other, "y")]),
            )],
        );
        let modifiers = stack
            .component::<AttributeModifiers>()
            .expect("modifiers")
            .modifiers;
        let entry = &modifiers[0];
        assert_eq!(
            entry.modifier.id.to_string(),
            "minecraft:base_attack_damage"
        );
        assert_eq!(
            modifiers[1].modifier.id.to_string(),
            "minecraft:ffffffff-0000-0000-0000-000000000001"
        );
        assert_eq!(
            entry.modifier.operation,
            AttributeModifierOperation::AddMultipliedBase
        );
        assert_eq!(entry.slot, EquipmentSlotGroup::Mainhand);
    }
}
