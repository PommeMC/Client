//! Item stacks from their saved NBT: `ItemStack.OPTIONAL_CODEC`, and the
//! layout before 1.20.5 that the data fixers turned into it.

use pomme_registry::builtin::{DataComponentKind, ItemKind};
use simdnbt::owned::{NbtCompound, NbtTag};

use crate::components::{
    Component, CustomModelData, CustomName, Damage, DyedColor, Lore, NbtComponent, Unbreakable,
    nbt_component, nbt_int, parse_identifier,
};
use crate::{ComponentPatch, ItemStack, ItemStackData};

/// First protocol with item components (1.20.5).
const COMPONENTS_PROTOCOL: i32 = 766;
/// First protocol that saves text components as NBT, not as JSON strings
/// (1.21.5).
const NBT_TEXT_PROTOCOL: i32 = 770;
/// `ItemStack.MAP_CODEC`'s `count` range.
const COUNT_RANGE: std::ops::RangeInclusive<i32> = 1..=99;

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

impl ItemStack {
    /// `ItemStack.OPTIONAL_CODEC`: an empty compound is the empty stack.
    /// `None` for a compound the codec rejects, or one naming an item pomme
    /// lacks. A component pomme doesn't read from NBT is left out, as is any
    /// other data a stack held before 1.20.5.
    pub fn from_nbt(compound: &NbtCompound, format: ItemNbtFormat) -> Option<Self> {
        match format {
            ItemNbtFormat::Legacy => Some(legacy_stack(compound)),
            _ if compound.is_empty() => Some(Self::Empty),
            _ => current_stack(compound, format),
        }
    }
}

/// An item by name; `None` for air, which no stack holds.
fn item_kind(tag: &NbtTag) -> Option<ItemKind> {
    let kind = ItemKind::try_from(&parse_identifier(&tag.string()?.to_str())?).ok()?;
    (kind != ItemKind::Air).then_some(kind)
}

fn current_stack(compound: &NbtCompound, format: ItemNbtFormat) -> Option<ItemStack> {
    let kind = item_kind(compound.get("id")?)?;
    let count = match compound.get("count") {
        Some(tag) => nbt_int(tag).filter(|count| COUNT_RANGE.contains(count))?,
        None => 1,
    };
    let component_patch = match compound.get("components") {
        Some(NbtTag::Compound(components)) => patch_from_nbt(components, format)?,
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
fn patch_from_nbt(components: &NbtCompound, format: ItemNbtFormat) -> Option<ComponentPatch> {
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
        match nbt_component(kind, tag, format) {
            NbtComponent::Value(bytes) => patch.set(kind, bytes),
            NbtComponent::Invalid => return None,
            NbtComponent::Unread => {}
        }
    }
    Some(patch)
}

/// `ItemStack.of` before 1.20.5, and what `ItemStackComponentizationFix`
/// makes of its `tag`; a stack with no item or count is the empty one.
fn legacy_stack(compound: &NbtCompound) -> ItemStack {
    let Some(kind) = compound.get("id").and_then(item_kind) else {
        return ItemStack::Empty;
    };
    let count = i32::from(compound.byte("Count").unwrap_or(0));
    let component_patch = compound
        .compound("tag")
        .map(legacy_patch)
        .unwrap_or_default();
    ItemStack::from(ItemStackData {
        kind,
        count,
        component_patch,
    })
}

// TODO: the rest of `tag` is `custom_data`, and `Enchantments`, `Trim`,
// `SkullOwner`, `Potion` and the other tags the fixer moves are their
// components.
fn legacy_patch(tag: &NbtCompound) -> ComponentPatch {
    let format = ItemNbtFormat::Legacy;
    let mut patch = ComponentPatch::default();
    if let Some(damage) = tag
        .get("Damage")
        .and_then(|tag| Damage::from_nbt(tag, format))
    {
        patch.write(&damage);
    }
    if tag.byte("Unbreakable").is_some_and(|flag| flag != 0) {
        patch.write(&Unbreakable);
    }
    if let Some(model) = tag
        .get("CustomModelData")
        .and_then(|tag| CustomModelData::from_nbt(tag, format))
    {
        patch.write(&model);
    }
    let display = tag.compound("display");
    if let Some(name) = display
        .and_then(|display| display.get("Name"))
        .and_then(|tag| CustomName::from_nbt(tag, format))
    {
        patch.write(&name);
    }
    if let Some(lore) = display
        .and_then(|display| display.get("Lore"))
        .and_then(|tag| Lore::from_nbt(tag, format))
    {
        patch.write(&lore);
    }
    if let Some(color) = display
        .and_then(|display| display.get("color"))
        .and_then(|tag| DyedColor::from_nbt(tag, format))
    {
        patch.write(&color);
    }
    patch
}

#[cfg(test)]
mod tests {
    use simdnbt::owned::NbtList;

    use super::*;
    use crate::components::Text;

    fn compound(values: Vec<(&str, NbtTag)>) -> NbtCompound {
        NbtCompound::from_values(values.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    fn text(json: &str) -> Text {
        Text::from_nbt(&NbtTag::String(json.into()), ItemNbtFormat::JsonText).expect("text")
    }

    fn chestplate(count: Option<NbtTag>, components: Vec<(&str, NbtTag)>) -> NbtCompound {
        let mut values = vec![
            ("id", NbtTag::String("minecraft:leather_chestplate".into())),
            ("components", NbtTag::Compound(compound(components))),
        ];
        values.extend(count.map(|count| ("count", count)));
        compound(values)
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
                ("!minecraft:lore", NbtTag::Compound(NbtCompound::new())),
            ],
        );
        let stack = ItemStack::from_nbt(&nbt, ItemNbtFormat::Current).expect("stack");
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
        let stack = |count| ItemStack::from_nbt(&chestplate(count, vec![]), ItemNbtFormat::Current);
        assert_eq!(stack(None).map(|stack| stack.count()), Some(1));
        assert_eq!(
            stack(Some(NbtTag::Int(99))).map(|stack| stack.count()),
            Some(99)
        );
        assert_eq!(stack(Some(NbtTag::Int(0))), None);
        assert_eq!(stack(Some(NbtTag::Int(100))), None);
    }

    #[test]
    fn an_empty_compound_is_the_empty_stack_and_air_is_no_stack() {
        let empty = NbtCompound::new();
        assert_eq!(
            ItemStack::from_nbt(&empty, ItemNbtFormat::Current),
            Some(ItemStack::Empty)
        );
        let air = compound(vec![("id", NbtTag::String("minecraft:air".into()))]);
        assert_eq!(ItemStack::from_nbt(&air, ItemNbtFormat::Current), None);
        let unknown = compound(vec![("id", NbtTag::String("minecraft:nope".into()))]);
        assert_eq!(ItemStack::from_nbt(&unknown, ItemNbtFormat::Current), None);
    }

    #[test]
    fn a_component_its_codec_rejects_fails_the_stack() {
        let bad = chestplate(None, vec![("minecraft:damage", NbtTag::Int(-1))]);
        assert_eq!(ItemStack::from_nbt(&bad, ItemNbtFormat::Current), None);
        let unknown = chestplate(None, vec![("minecraft:nope", NbtTag::Int(1))]);
        assert_eq!(ItemStack::from_nbt(&unknown, ItemNbtFormat::Current), None);
    }

    #[test]
    fn a_component_pomme_does_not_read_is_left_out() {
        let nbt = chestplate(
            None,
            vec![("minecraft:rarity", NbtTag::String("epic".into()))],
        );
        let stack = ItemStack::from_nbt(&nbt, ItemNbtFormat::Current).expect("stack");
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
            ItemStack::from_nbt(&nbt, format)
                .and_then(|stack| stack.component::<CustomName>())
                .map(|name| name.name)
        };
        let json = NbtTag::String(r#"{"text":"Hi"}"#.into());
        assert_eq!(
            name(ItemNbtFormat::JsonText, json.clone()),
            Some(text(r#"{"text":"Hi"}"#))
        );
        assert_eq!(name(ItemNbtFormat::JsonText, NbtTag::Int(1)), None);
        let literal = NbtTag::String("Hi".into());
        assert_eq!(name(ItemNbtFormat::Current, literal), Some(text(r#""Hi""#)));
        let nbt = NbtTag::Compound(compound(vec![("text", NbtTag::String("Hi".into()))]));
        assert!(name(ItemNbtFormat::Current, nbt).is_some());
    }

    #[test]
    fn a_stack_before_1_20_5_reads_its_tag_as_components() {
        let lore = NbtList::String(vec![r#"{"text":"a"}"#.into()]);
        let display = compound(vec![
            ("color", NbtTag::Int(255)),
            ("Name", NbtTag::String(r#"{"text":"x"}"#.into())),
            ("Lore", NbtTag::List(lore)),
        ]);
        let tag = compound(vec![
            ("Damage", NbtTag::Int(3)),
            ("Unbreakable", NbtTag::Byte(1)),
            ("display", NbtTag::Compound(display)),
        ]);
        let nbt = compound(vec![
            ("id", NbtTag::String("minecraft:leather_chestplate".into())),
            ("Count", NbtTag::Byte(4)),
            ("tag", NbtTag::Compound(tag)),
        ]);
        let stack = ItemStack::from_nbt(&nbt, ItemNbtFormat::Legacy).expect("stack");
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
    }

    #[test]
    fn a_legacy_stack_with_no_item_or_count_is_empty() {
        let id = ("id", NbtTag::String("minecraft:stone".into()));
        let no_count = compound(vec![id.clone()]);
        assert_eq!(
            ItemStack::from_nbt(&no_count, ItemNbtFormat::Legacy),
            Some(ItemStack::Empty)
        );
        let no_item = compound(vec![("Count", NbtTag::Byte(1))]);
        assert_eq!(
            ItemStack::from_nbt(&no_item, ItemNbtFormat::Legacy),
            Some(ItemStack::Empty)
        );
    }
}
