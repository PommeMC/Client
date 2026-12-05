//! Item stacks from their saved NBT: `ItemStack.OPTIONAL_CODEC`, and the
//! layout before 1.20.5 that the data fixers turned into it.

use pomme_registry::builtin::{DataComponentKind, ItemKind};
use simdnbt::Mutf8Str;
use simdnbt::owned::{NbtCompound, NbtList, NbtTag};

use crate::components::{
    COMPOUND_ID, Component, CustomData, CustomModelData, CustomName, Damage, DyedColor, END_ID,
    EnchantmentGlintOverride, Enchantments, ItemName, Lore, NbtComponent, PotionContents, Profile,
    StoredEnchantments, Text, Trim, Unbreakable, nbt_builtin, nbt_component, nbt_data_entry,
    nbt_int, parse_identifier,
};
use crate::hash::Names;
use crate::{ComponentPatch, ItemStack, ItemStackData};

/// First protocol with item components (1.20.5).
const COMPONENTS_PROTOCOL: i32 = 766;
/// First protocol that saves text components as NBT, not as JSON strings
/// (1.21.5).
const NBT_TEXT_PROTOCOL: i32 = 770;
/// `ItemStack.MAP_CODEC`'s `count` range.
const COUNT_RANGE: std::ops::RangeInclusive<i32> = 1..=99;
/// `ItemEnchantments.LEVEL_CODEC`'s top level.
const MAX_ENCHANTMENT_LEVEL: i32 = 255;

/// The tags of a stack before 1.20.5 that the data fixers move into
/// components whatever the item, so `tag` no longer holds them.
// TODO: the components pomme doesn't read: `RepairCost`, `BlockStateTag`,
// `EntityTag`, `BlockEntityTag`, `HideFlags`, `AttributeModifiers`,
// `CanDestroy`, `CanPlaceOn`, the crossbow, bundle, map, firework and book
// tags, and `CustomPotionEffects`, whose effect ids are numbers.
const COMPONENT_TAGS: [&str; 30] = [
    "Damage",
    "RepairCost",
    "CustomModelData",
    "BlockStateTag",
    "EntityTag",
    "BlockEntityTag",
    "Unbreakable",
    "Enchantments",
    "HideFlags",
    "Trim",
    "Charged",
    "ChargedProjectiles",
    "Items",
    "map",
    "Decorations",
    "DebugProperty",
    "instrument",
    "Recipes",
    "CanDestroy",
    "CanPlaceOn",
    "AttributeModifiers",
    "pages",
    "title",
    "filtered_title",
    "author",
    "resolved",
    "generation",
    "LodestonePos",
    "LodestoneDimension",
    "LodestoneTracked",
];

/// What `display` holds that the fixer moves into components.
const DISPLAY_TAGS: [&str; 4] = ["Name", "Lore", "color", "LocName"];

const POTIONS: [ItemKind; 4] = [
    ItemKind::Potion,
    ItemKind::SplashPotion,
    ItemKind::LingeringPotion,
    ItemKind::TippedArrow,
];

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
fn item_kind(tag: &NbtTag) -> Option<ItemKind> {
    let kind = ItemKind::try_from(&parse_identifier(&tag.string()?.to_str())?).ok()?;
    (kind != ItemKind::Air).then_some(kind)
}

fn current_stack(compound: &NbtCompound, ctx: &ItemNbtContext) -> Option<ItemStack> {
    let kind = item_kind(compound.get("id")?)?;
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

/// `ItemStack.of` before 1.20.5, and what `ItemStackComponentizationFix`
/// makes of its `tag`; a stack with no item or count is the empty one.
fn legacy_stack(compound: &NbtCompound, ctx: &ItemNbtContext) -> ItemStack {
    let Some(kind) = compound.get("id").and_then(item_kind) else {
        return ItemStack::Empty;
    };
    let count = i32::from(compound.byte("Count").unwrap_or(0));
    let component_patch = compound
        .compound("tag")
        .map(|tag| legacy_patch(tag, kind, ctx))
        .unwrap_or_default();
    ItemStack::from(ItemStackData {
        kind,
        count,
        component_patch,
    })
}

fn set<T: Component>(patch: &mut ComponentPatch, value: Option<T>) {
    if let Some(value) = value {
        patch.write(&value);
    }
}

/// `ItemStackComponentizationFix.makeRule`, for the components pomme reads.
fn legacy_patch(tag: &NbtCompound, item: ItemKind, ctx: &ItemNbtContext) -> ComponentPatch {
    let read = |key| tag.get(key);
    let mut patch = ComponentPatch::default();
    set(
        &mut patch,
        read("Damage").and_then(|tag| Damage::from_nbt(tag, ctx)),
    );
    let model = read("CustomModelData").and_then(|tag| CustomModelData::from_nbt(tag, ctx));
    set(&mut patch, model);
    set(
        &mut patch,
        read("Trim").and_then(|tag| Trim::from_nbt(tag, ctx)),
    );
    let unbreakable = tag.byte("Unbreakable").is_some_and(|flag| flag != 0);
    set(&mut patch, unbreakable.then_some(Unbreakable));
    if let Some(display) = tag.compound("display") {
        legacy_display(&mut patch, display, ctx);
    }
    legacy_enchantments(&mut patch, tag.get("Enchantments"), ctx, |levels| {
        Enchantments { levels }
    });
    if item == ItemKind::EnchantedBook {
        let stored = tag.get("StoredEnchantments");
        legacy_enchantments(&mut patch, stored, ctx, |levels| StoredEnchantments {
            levels,
        });
    }
    if item == ItemKind::PlayerHead {
        set(
            &mut patch,
            tag.get("SkullOwner").and_then(Profile::from_legacy_nbt),
        );
    }
    if POTIONS.contains(&item) {
        set(&mut patch, legacy_potion(tag));
    }
    let custom = CustomData::from_entries(|bytes| write_leftovers(bytes, tag, item, false));
    set(&mut patch, custom);
    patch
}

/// `fixDisplay`: the name, lore, dye and translated name.
fn legacy_display(patch: &mut ComponentPatch, display: &NbtCompound, ctx: &ItemNbtContext) {
    let format = ctx.format;
    let name = display
        .get("Name")
        .and_then(|tag| Text::from_nbt(tag, format));
    set(patch, name.map(|name| CustomName { name }));
    if let Some(NbtList::String(lines)) = display.list("Lore") {
        let lines = lines
            .iter()
            .filter_map(|line| Text::from_string(line, format));
        patch.write(&Lore {
            lines: lines.collect(),
        });
    }
    set(
        patch,
        display
            .get("color")
            .and_then(|tag| DyedColor::from_nbt(tag, ctx)),
    );
    let localized = display
        .string("LocName")
        .map(|key| Text::translatable(&key.to_str()));
    set(patch, localized.map(|name| ItemName { name }));
}

/// `fixEnchantments`: a list of `id` and `lvl`, whose levels are kept
/// from one to 255; a list with none left only makes the stack shine.
fn legacy_enchantments<T: Component>(
    patch: &mut ComponentPatch,
    list: Option<&NbtTag>,
    ctx: &ItemNbtContext,
    component: impl FnOnce(Vec<(pomme_registry::data::Enchantment, i32)>) -> T,
) {
    let Some(list) = list else {
        return;
    };
    let entries = match list.list() {
        Some(NbtList::Compound(entries)) => entries.as_slice(),
        _ => &[],
    };
    let levels = entries.iter().filter_map(|entry| {
        let level = nbt_int(entry.get("lvl")?)?.clamp(0, MAX_ENCHANTMENT_LEVEL);
        let enchantment = nbt_data_entry(&entry.string("id")?.to_str(), ctx.names)?;
        (level > 0).then_some((enchantment, level))
    });
    let levels: Vec<_> = levels.collect();
    if levels.is_empty() {
        patch.write(&EnchantmentGlintOverride { glint: true });
    } else {
        patch.write(&component(levels));
    }
}

/// `fixPotionContents`.
fn legacy_potion(tag: &NbtCompound) -> Option<PotionContents> {
    let potion = tag
        .string("Potion")
        .filter(|name| &*name.to_str() != "minecraft:empty")
        .and_then(|name| nbt_builtin(&name.to_str()));
    let custom_color = tag.get("CustomPotionColor").and_then(nbt_int);
    (potion.is_some() || custom_color.is_some()).then(|| PotionContents {
        potion,
        custom_color,
        ..PotionContents::default()
    })
}

/// Whether the fixer moves the tag `name` into a component for `item`.
fn is_component_tag(name: &str, item: ItemKind) -> bool {
    match name {
        "StoredEnchantments" => item == ItemKind::EnchantedBook,
        "SkullOwner" => item == ItemKind::PlayerHead,
        "Potion" | "CustomPotionColor" | "CustomPotionEffects" => POTIONS.contains(&item),
        name => COMPONENT_TAGS.contains(&name),
    }
}

/// Appends the entries of `tag` no component takes, which become the stack's
/// `custom_data`, as the compound's bytes with the tags written where they
/// are; what `display` keeps goes under it. Whether any was written.
fn write_leftovers(bytes: &mut Vec<u8>, tag: &NbtCompound, item: ItemKind, display: bool) -> bool {
    let mut scratch = Vec::new();
    let mut wrote = false;
    for (key, value) in tag.iter() {
        let name = key.to_str();
        if display && DISPLAY_TAGS.contains(&&*name) || !display && is_component_tag(&name, item) {
            continue;
        }
        match value {
            NbtTag::Compound(inner) if !display && &*name == "display" => {
                let mark = bytes.len();
                push_header(bytes, COMPOUND_ID, key);
                if write_leftovers(bytes, inner, item, true) {
                    bytes.push(END_ID);
                    wrote = true;
                } else {
                    bytes.truncate(mark);
                }
            }
            value => {
                scratch.clear();
                value.write(&mut scratch);
                push_header(bytes, scratch[0], key);
                bytes.extend_from_slice(&scratch[1..]);
                wrote = true;
            }
        }
    }
    wrote
}

fn push_header(bytes: &mut Vec<u8>, id: u8, name: &Mutf8Str) {
    let name = name.as_bytes();
    bytes.push(id);
    bytes.extend_from_slice(&(name.len() as u16).to_be_bytes());
    bytes.extend_from_slice(name);
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::{EntityKind, Potion};
    use pomme_registry::data::{Enchantment, TrimMaterial, TrimPattern};
    use pomme_registry::{Holder, HolderSet, Identifier, Registry};
    use simdnbt::Mutf8String;

    use super::*;
    use crate::components::{EquipmentSlot, Equippable, PlayerSkinPatch, ProfileContents};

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
        let nbt = chestplate(None, vec![("minecraft:rarity", string("epic"))]);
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
}
