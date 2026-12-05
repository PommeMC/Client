//! Item stacks before 1.20.5: what `ItemStackComponentizationFix` and the
//! fixers after it make of `id`, `Count` and `tag`, for the components
//! pomme reads.

use pomme_registry::builtin::{DataComponentKind, ItemKind};
use pomme_registry::data::Enchantment;
use simdnbt::owned::{NbtCompound, NbtList, NbtTag};

use crate::components::{
    AttributeModifier, AttributeModifierDisplay, AttributeModifierOperation, AttributeModifiers,
    AttributeModifiersEntry, BlockItemStateProperties, BundleContents, COMPOUND_ID,
    ChargedProjectiles, Component, CustomData, CustomModelData, CustomName, Damage, DyedColor,
    END_ID, EnchantmentGlintOverride, Enchantments, EquipmentSlotGroup, FireworkExplosion,
    FireworkExplosionShape, ItemName, Lore, PotionContents, Profile, StoredEnchantments, Text,
    TooltipDisplay, Trim, Unbreakable, nbt_builtin, nbt_color_ints, nbt_data_entry, nbt_int,
    parse_identifier, push_entry, push_header,
};
use crate::nbt::{COUNT_RANGE, item_kind};
use crate::{ComponentPatch, ItemNbtContext, ItemStack, ItemStackData};

/// `ItemEnchantments.LEVEL_CODEC`'s top level.
const MAX_ENCHANTMENT_LEVEL: i32 = 255;
/// `DyedItemColor.LEATHER_COLOR`, the colour a hidden dye gets when the
/// stack has none.
const DEFAULT_DYE: i32 = 10_511_680;

const POTIONS: [ItemKind; 4] = [
    ItemKind::Potion,
    ItemKind::SplashPotion,
    ItemKind::LingeringPotion,
    ItemKind::TippedArrow,
];

const BUCKETS: [ItemKind; 6] = [
    ItemKind::PufferfishBucket,
    ItemKind::SalmonBucket,
    ItemKind::CodBucket,
    ItemKind::TropicalFishBucket,
    ItemKind::AxolotlBucket,
    ItemKind::TadpoleBucket,
];

const BUCKET_TAGS: [&str; 10] = [
    "NoAI",
    "Silent",
    "NoGravity",
    "Glowing",
    "Invulnerable",
    "Health",
    "Age",
    "Variant",
    "HuntingCooldown",
    "BucketVariantTag",
];

/// The tags every stack has the fixer move into components.
// TODO: `RepairCost`, `EntityTag`, `BlockEntityTag`, `CanDestroy`,
// `CanPlaceOn` and the tags the items below keep for components pomme has
// no type for are dropped, not read.
const COMMON_TAGS: [&str; 13] = [
    "HideFlags",
    "Damage",
    "RepairCost",
    "CustomModelData",
    "BlockStateTag",
    "EntityTag",
    "BlockEntityTag",
    "Unbreakable",
    "Enchantments",
    "CanDestroy",
    "CanPlaceOn",
    "AttributeModifiers",
    "Trim",
];

/// What `display` holds that the fixer moves into components.
const DISPLAY_TAGS: [&str; 4] = ["Name", "Lore", "color", "LocName"];
const MAP_DISPLAY_TAGS: [&str; 5] = ["Name", "Lore", "color", "LocName", "MapColor"];
const FIREWORKS_TAGS: [&str; 2] = ["Explosions", "Flight"];
const EXPLOSION_TAGS: [&str; 5] = ["Type", "Colors", "FadeColors", "Trail", "Flicker"];

/// Block state properties `BOOLEAN_BLOCK_STATE_PROPERTIES` reads as booleans.
const BOOLEAN_PROPERTIES: [&str; 47] = [
    "attached",
    "bottom",
    "conditional",
    "disarmed",
    "drag",
    "enabled",
    "extended",
    "eye",
    "falling",
    "hanging",
    "has_bottle_0",
    "has_bottle_1",
    "has_bottle_2",
    "has_record",
    "has_book",
    "inverted",
    "in_wall",
    "lit",
    "locked",
    "occupied",
    "open",
    "persistent",
    "powered",
    "short",
    "signal_fire",
    "snowy",
    "triggered",
    "unstable",
    "waterlogged",
    "berries",
    "bloom",
    "shrieking",
    "can_summon",
    "up",
    "down",
    "north",
    "east",
    "south",
    "west",
    "slot_0_occupied",
    "slot_1_occupied",
    "slot_2_occupied",
    "slot_3_occupied",
    "slot_4_occupied",
    "slot_5_occupied",
    "cracked",
    "crafting",
];

/// `AttributeModifierIdFix.ID_MAP`: the ids that took the place of modifier
/// UUIDs.
const MODIFIER_IDS: [(u128, &str); 40] = [
    (
        0x736565d2e1a7403da3f81aeb3e302542,
        "minecraft:creative_mode_block_range",
    ),
    (
        0x98491ef697b14584ae8271a8cc85cf73,
        "minecraft:creative_mode_entity_range",
    ),
    (0x91aeaa56376b4498935b2f7f68070635, "minecraft:effect.speed"),
    (
        0x7107de5e7ce84030940e514c1f160890,
        "minecraft:effect.slowness",
    ),
    (0xaf8b6e3f33284c0aaa365ba2bb9dbef3, "minecraft:effect.haste"),
    (
        0x55fced67e92a486e9800b47f202c4386,
        "minecraft:effect.mining_fatigue",
    ),
    (
        0x648d70646a604f598abec2c23a6dd7a9,
        "minecraft:effect.strength",
    ),
    (
        0xc0105bf3aef846b09ebc92943757ccbe,
        "minecraft:effect.jump_boost",
    ),
    (
        0x22653b89116e49dc9b6b9971489b5be5,
        "minecraft:effect.weakness",
    ),
    (
        0x5d6f0ba2118646acb896c61c5cee99cc,
        "minecraft:effect.health_boost",
    ),
    (
        0xeae29cf0701e4ed6883a96f798f3dab5,
        "minecraft:effect.absorption",
    ),
    (0x03c3c89d70374b42869fb146bcb64d2e, "minecraft:effect.luck"),
    (
        0xcc5af1422bd24215b6362605aed11727,
        "minecraft:effect.unluck",
    ),
    (0x6555be7463b341f1a24577833b3c2562, "minecraft:evil"),
    (0x1eaf83ff72074596b37ad7a07b3ec4ce, "minecraft:powder_snow"),
    (0x662a6b8dda3e4c1c881396ea6097278d, "minecraft:sprinting"),
    (0x020e0dfb87ae46539556831010e291a0, "minecraft:attacking"),
    (0x766bfa6411f311ea8d71362b9e155667, "minecraft:baby"),
    (0x7e0292f2943448d5a29f9583af7df27f, "minecraft:covered"),
    (0x9e36292401de4ddda2b2d0f7a405a174, "minecraft:suffocating"),
    (0x5cd17e52a79a43d3a52990fde04b181e, "minecraft:drinking"),
    (0xb9766b5995664402bc1f2ee2a276d836, "minecraft:baby"),
    (0x49455a497ec545bab8863b90b23a1718, "minecraft:attacking"),
    (0x845db27cc624495f8c9f6020a9a58b6b, "minecraft:armor.boots"),
    (
        0xd8499b040e664726ab2964469d734e0d,
        "minecraft:armor.leggings",
    ),
    (
        0x9f3d476dc1184544836564846904b48e,
        "minecraft:armor.chestplate",
    ),
    (0x2ad3f246fee14e67b88669fd380bb150, "minecraft:armor.helmet"),
    (0xc1c727718b8eba4aace081a93c8928b2, "minecraft:armor.body"),
    (
        0xb572ecd2ac0c4071abde9594af072a37,
        "minecraft:enchantment.fire_protection",
    ),
    (
        0x40a9968f5c664e2fb7f42ec2f4b3e450,
        "minecraft:enchantment.blast_protection",
    ),
    (
        0x07a65791f64d4e7986c7f83932f007ec,
        "minecraft:enchantment.respiration",
    ),
    (
        0x60b1b7dbfffd4ad0817cd6c6a93d8a45,
        "minecraft:enchantment.aqua_affinity",
    ),
    (
        0x11dc269a447646c0aff39e17d7eb6801,
        "minecraft:enchantment.depth_strider",
    ),
    (
        0x87f46a96686f4796b03522e16ee9e038,
        "minecraft:enchantment.soul_speed",
    ),
    (
        0xb9716dbd50df4080850e70347d24e687,
        "minecraft:enchantment.soul_speed",
    ),
    (
        0x92437d00c3a74f2e8f6c1f21585d5dd0,
        "minecraft:enchantment.swift_sneak",
    ),
    (
        0x5d3d087bdebe4037b53ed84f3ff51f17,
        "minecraft:enchantment.sweeping_edge",
    ),
    (
        0x3ceb37c0db6246b5bd02785457b01d96,
        "minecraft:enchantment.efficiency",
    ),
    (
        0xcb3f55d3645c4f38a4979c13a33db5cf,
        "minecraft:base_attack_damage",
    ),
    (
        0xfa233e1c41804865b01bbcce9785aca3,
        "minecraft:base_attack_speed",
    ),
];

/// `AttributeModifierIdFix.NAME_MAP`.
const MODIFIER_NAMES: [(&str, &str); 5] = [
    ("Random spawn bonus", "minecraft:random_spawn_bonus"),
    (
        "Random zombie-spawn bonus",
        "minecraft:zombie_random_spawn_bonus",
    ),
    ("Leader zombie bonus", "minecraft:leader_zombie_bonus"),
    (
        "Zombie reinforcement callee charge",
        "minecraft:reinforcement_callee_charge",
    ),
    (
        "Zombie reinforcement caller charge",
        "minecraft:reinforcement_caller_charge",
    ),
];

/// `AttributeIdPrefixFix.PREFIXES`.
const ATTRIBUTE_PREFIXES: [&str; 4] = ["generic.", "horse.", "player.", "zombie."];

/// `ItemStack.of` before 1.20.5, and what `ItemStackComponentizationFix`
/// makes of its `tag`; a stack with no item or count is the empty one.
pub(crate) fn legacy_stack(compound: &NbtCompound, ctx: &ItemNbtContext) -> ItemStack {
    let Some(kind) = compound
        .get("id")
        .and_then(NbtTag::string)
        .and_then(item_kind)
    else {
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

/// `Dynamic.asBoolean`: any number, not zero.
fn flag(tag: Option<&NbtTag>) -> bool {
    tag.and_then(nbt_int).is_some_and(|flag| flag != 0)
}

/// What the fixer takes out of `tag`, as the components pomme reads.
fn legacy_patch(tag: &NbtCompound, item: ItemKind, ctx: &ItemNbtContext) -> ComponentPatch {
    let hide = tag.get("HideFlags").and_then(nbt_int).unwrap_or(0);
    let hides = |flag: i32| hide & flag != 0;
    let mut patch = ComponentPatch::default();
    let mut hidden = Vec::new();

    let damage = tag.get("Damage").and_then(|tag| Damage::from_nbt(tag, ctx));
    set(&mut patch, damage.filter(|damage| damage.amount != 0));
    let model = tag.get("CustomModelData").and_then(nbt_int);
    set(&mut patch, model.map(legacy_model));
    let block_state = tag.get("BlockStateTag").and_then(legacy_block_state);
    set(&mut patch, block_state);

    if flag(tag.get("Unbreakable")) {
        patch.write(&Unbreakable);
        if hides(4) {
            hidden.push(DataComponentKind::Unbreakable);
        }
    }

    let enchantments = tag.get("Enchantments");
    let hide_enchantments = hides(1);
    legacy_enchantments(&mut patch, enchantments, ctx, hide_enchantments, |levels| {
        Enchantments { levels }
    });
    if hide_enchantments && patch.has(DataComponentKind::Enchantments) {
        hidden.push(DataComponentKind::Enchantments);
    }
    if item == ItemKind::EnchantedBook {
        let stored = tag.get("StoredEnchantments");
        let hide_stored = hides(32);
        legacy_enchantments(&mut patch, stored, ctx, hide_stored, |levels| {
            StoredEnchantments { levels }
        });
        if hide_stored && patch.has(DataComponentKind::StoredEnchantments) {
            hidden.push(DataComponentKind::StoredEnchantments);
        }
    }

    let display = tag.compound("display");
    legacy_display(&mut patch, display, hides(64), ctx);
    if hides(64) {
        hidden.push(DataComponentKind::DyedColor);
    }

    if tag.get("CanDestroy").is_some() && hides(8) {
        hidden.push(DataComponentKind::CanBreak);
    }
    if tag.get("CanPlaceOn").is_some() && hides(16) {
        hidden.push(DataComponentKind::CanPlaceOn);
    }
    if let Some(modifiers) = tag.get("AttributeModifiers") {
        set(&mut patch, legacy_attribute_modifiers(modifiers));
        if hides(2) {
            hidden.push(DataComponentKind::AttributeModifiers);
        }
    }
    if let Some(trim) = tag.get("Trim") {
        set(&mut patch, Trim::from_nbt(trim, ctx));
        if hides(128) {
            hidden.push(DataComponentKind::Trim);
        }
    }

    if item == ItemKind::Crossbow {
        let projectiles = tag.get("ChargedProjectiles");
        set(
            &mut patch,
            projectiles
                .and_then(|tag| legacy_stacks(tag, ctx))
                .map(|items| ChargedProjectiles { items }),
        );
    }
    if item == ItemKind::Bundle {
        let items = tag.get("Items").and_then(|tag| legacy_stacks(tag, ctx));
        set(&mut patch, items.map(|items| BundleContents { items }));
    }
    if item == ItemKind::FireworkStar {
        let explosion = tag.compound("Explosion");
        set(&mut patch, explosion.map(legacy_explosion));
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

    if hides(32) {
        hide_additional(&mut patch, tag, item, &mut hidden);
    }
    if !hidden.is_empty() {
        patch.write(&TooltipDisplay {
            hide_tooltip: false,
            hidden_components: hidden,
        });
    }

    let custom = CustomData::from_entries(|bytes| write_leftovers(bytes, tag, item, None));
    set(&mut patch, custom);
    patch
}

/// `TooltipDisplayComponentFix`: `hide_additional_tooltip` hides the
/// components that are shown as extra lines, the ones the stack has.
fn hide_additional(
    patch: &mut ComponentPatch,
    tag: &NbtCompound,
    item: ItemKind,
    hidden: &mut Vec<DataComponentKind>,
) {
    let present = [
        (
            DataComponentKind::BlockState,
            patch.has(DataComponentKind::BlockState),
        ),
        (
            DataComponentKind::BundleContents,
            patch.has(DataComponentKind::BundleContents),
        ),
        (
            DataComponentKind::ChargedProjectiles,
            patch.has(DataComponentKind::ChargedProjectiles),
        ),
        (
            DataComponentKind::FireworkExplosion,
            patch.has(DataComponentKind::FireworkExplosion),
        ),
        (
            DataComponentKind::PotionContents,
            patch.has(DataComponentKind::PotionContents),
        ),
        (
            DataComponentKind::Fireworks,
            item == ItemKind::FireworkRocket && tag.get("Fireworks").is_some(),
        ),
        (
            DataComponentKind::Instrument,
            item == ItemKind::GoatHorn && tag.get("instrument").is_some(),
        ),
        (
            DataComponentKind::MapId,
            item == ItemKind::FilledMap && tag.get("map").is_some(),
        ),
        (
            DataComponentKind::WrittenBookContent,
            item == ItemKind::WrittenBook,
        ),
    ];
    hidden.extend(
        present
            .into_iter()
            .filter_map(|(kind, present)| present.then_some(kind)),
    );
}

/// `CustomModelData` as it was a single number.
fn legacy_model(value: i32) -> CustomModelData {
    CustomModelData {
        floats: vec![value as f32],
        ..CustomModelData::default()
    }
}

/// `fixDisplay`: the name, lore, dye and translated name.
fn legacy_display(
    patch: &mut ComponentPatch,
    display: Option<&NbtCompound>,
    hide_dye: bool,
    ctx: &ItemNbtContext,
) {
    let format = ctx.format;
    let color = display
        .and_then(|display| display.get("color"))
        .and_then(|tag| DyedColor::from_nbt(tag, ctx));
    set(
        patch,
        color.or(hide_dye.then_some(DyedColor { rgb: DEFAULT_DYE })),
    );
    let Some(display) = display else {
        return;
    };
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
    let localized = display
        .string("LocName")
        .map(|key| Text::translatable(&key.to_str()));
    set(patch, localized.map(|name| ItemName { name }));
}

/// `fixEnchantments`: a list of `id` and `lvl`, whose levels are kept
/// from one to 255. A list with none left only makes the stack shine, and
/// a hidden one is kept empty.
fn legacy_enchantments<T: Component>(
    patch: &mut ComponentPatch,
    list: Option<&NbtTag>,
    ctx: &ItemNbtContext,
    hide: bool,
    component: impl FnOnce(Vec<(Enchantment, i32)>) -> T,
) {
    let entries = match list.and_then(NbtTag::list) {
        Some(NbtList::Compound(entries)) => entries.as_slice(),
        _ => &[],
    };
    let levels = entries.iter().filter_map(|entry| {
        let level = nbt_int(entry.get("lvl")?)?.clamp(0, MAX_ENCHANTMENT_LEVEL);
        let enchantment = nbt_data_entry(&entry.string("id")?.to_str(), ctx.names)?;
        (level > 0).then_some((enchantment, level))
    });
    let levels: Vec<_> = levels.collect();
    let empty = levels.is_empty();
    if !empty || hide {
        patch.write(&component(levels));
    }
    if list.is_some() && empty {
        patch.write(&EnchantmentGlintOverride { glint: true });
    }
}

/// `fixBlockStateTag`: every value a string, a number or a boolean
/// property's value as its text.
fn legacy_block_state(tag: &NbtTag) -> Option<BlockItemStateProperties> {
    let NbtTag::Compound(compound) = tag else {
        return None;
    };
    let properties = compound.iter().map(|(name, value)| {
        let name = name.to_str();
        let text = match value {
            NbtTag::String(text) => text.to_string(),
            value if BOOLEAN_PROPERTIES.contains(&&*name) && nbt_int(value).is_some() => {
                (nbt_int(value)? != 0).to_string()
            }
            NbtTag::Float(value) => format!("{value:?}"),
            NbtTag::Double(value) => format!("{value:?}"),
            NbtTag::Long(value) => value.to_string(),
            value => nbt_int(value)?.to_string(),
        };
        Some((name.to_string(), text))
    });
    Some(BlockItemStateProperties {
        properties: properties.collect::<Option<_>>()?,
    })
}

/// A list of stacks as the templates a crossbow or a bundle holds; `None`
/// for a list the codec rejects and for an empty one, which sets nothing.
fn legacy_stacks(tag: &NbtTag, ctx: &ItemNbtContext) -> Option<Vec<ItemStack>> {
    let NbtList::Compound(stacks) = tag.list()? else {
        return None;
    };
    let items: Vec<_> = stacks
        .iter()
        .map(|stack| {
            let stack = legacy_stack(stack, ctx);
            let data = stack.as_present()?;
            COUNT_RANGE.contains(&data.count).then_some(stack)
        })
        .collect::<Option<_>>()?;
    (!items.is_empty()).then_some(items)
}

/// `fixFireworkExplosion`.
fn legacy_explosion(explosion: &NbtCompound) -> FireworkExplosion {
    let shape = match explosion.get("Type").and_then(nbt_int) {
        Some(1) => FireworkExplosionShape::LargeBall,
        Some(2) => FireworkExplosionShape::Star,
        Some(3) => FireworkExplosionShape::Creeper,
        Some(4) => FireworkExplosionShape::Burst,
        _ => FireworkExplosionShape::SmallBall,
    };
    let colors = |key| {
        explosion
            .get(key)
            .and_then(nbt_color_ints)
            .unwrap_or_default()
    };
    FireworkExplosion {
        shape,
        colors: colors("Colors"),
        fade_colors: colors("FadeColors"),
        has_trail: flag(explosion.get("Trail")),
        has_twinkle: flag(explosion.get("Flicker")),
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

/// `fixAttributeModifiers` and then `AttributeModifierIdFix` and
/// `AttributeIdPrefixFix`: each modifier's UUID, or name, becomes its id.
fn legacy_attribute_modifiers(tag: &NbtTag) -> Option<AttributeModifiers> {
    let entries = match tag.list()? {
        NbtList::Compound(entries) => entries.as_slice(),
        NbtList::Empty => &[],
        _ => return None,
    };
    let mut modifiers: Vec<(String, AttributeModifiersEntry)> = Vec::new();
    for entry in entries {
        let uuid = match entry.get("UUID") {
            Some(NbtTag::IntArray(parts)) => uuid_of(parts),
            _ => None,
        };
        let name = entry
            .string("Name")
            .map(|name| name.to_string())
            .unwrap_or_default();
        let amount = entry
            .get("Amount")
            .and_then(crate::components::nbt_double)
            .unwrap_or(0.0);
        let operation = match entry.get("Operation").and_then(nbt_int) {
            Some(1) => AttributeModifierOperation::AddMultipliedBase,
            Some(2) => AttributeModifierOperation::AddMultipliedTotal,
            _ => AttributeModifierOperation::AddValue,
        };
        let id_from_uuid = uuid.and_then(|uuid| {
            MODIFIER_IDS
                .iter()
                .find(|(known, _)| *known == uuid)
                .map(|(_, id)| *id)
        });
        let id_from_name = MODIFIER_NAMES
            .iter()
            .find(|(known, _)| *known == name)
            .map(|(_, id)| *id);
        let id = id_from_uuid.or(id_from_name).map_or_else(
            || match uuid {
                Some(uuid) => format!("minecraft:{}", uuid_text(uuid)),
                None => "minecraft:unknown".to_owned(),
            },
            str::to_owned,
        );
        let slot = match entry.get("Slot") {
            Some(slot) => EquipmentSlotGroup::from_name(&slot.string()?.to_str())?,
            None => EquipmentSlotGroup::Any,
        };
        let kind = nbt_builtin(&attribute_id(&entry.string("AttributeName")?.to_str()))?;
        let modifier = AttributeModifier {
            id: parse_identifier(&id)?,
            amount,
            operation,
        };
        let entry = AttributeModifiersEntry {
            kind,
            modifier,
            slot,
            display: AttributeModifierDisplay::Default,
        };
        match modifiers.iter_mut().find(|(known, _)| *known == id) {
            Some((_, known)) if id_from_uuid.is_none() && id_from_name.is_some() => {
                known.modifier.amount += amount;
            }
            Some((_, known)) => *known = entry,
            None => modifiers.push((id, entry)),
        }
    }
    Some(AttributeModifiers {
        modifiers: modifiers.into_iter().map(|(_, entry)| entry).collect(),
    })
}

/// `AttributeModifierIdFix.uuidFromIntArray`.
fn uuid_of(parts: &[i32]) -> Option<u128> {
    let parts: &[i32; 4] = parts.try_into().ok()?;
    Some(
        parts
            .iter()
            .fold(0, |uuid, part| uuid << 32 | u128::from(*part as u32)),
    )
}

/// `UUID.toString`, lower case.
fn uuid_text(uuid: u128) -> String {
    let hex = format!("{uuid:032x}");
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// `AttributeIdPrefixFix.replaceId`.
fn attribute_id(id: &str) -> String {
    let namespaced = if id.contains(':') {
        id.to_owned()
    } else {
        format!("minecraft:{id}")
    };
    ATTRIBUTE_PREFIXES
        .iter()
        .find_map(|prefix| namespaced.strip_prefix(&format!("minecraft:{prefix}")))
        .map_or_else(|| id.to_owned(), |rest| format!("minecraft:{rest}"))
}

/// Whether the fixer moves the tag `name` of `item` into a component.
fn is_component_tag(name: &str, item: ItemKind) -> bool {
    let kept = match name {
        "StoredEnchantments" => item == ItemKind::EnchantedBook,
        "SkullOwner" => item == ItemKind::PlayerHead,
        "Charged" | "ChargedProjectiles" => item == ItemKind::Crossbow,
        "Items" => item == ItemKind::Bundle,
        "map" | "Decorations" => item == ItemKind::FilledMap,
        "Potion" | "CustomPotionColor" | "custom_potion_effects" | "CustomPotionEffects" => {
            POTIONS.contains(&item)
        }
        "pages" | "filtered_pages" => {
            matches!(item, ItemKind::WritableBook | ItemKind::WrittenBook)
        }
        "title" | "filtered_title" | "author" | "resolved" | "generation" => {
            item == ItemKind::WrittenBook
        }
        "effects" => item == ItemKind::SuspiciousStew,
        "DebugProperty" => item == ItemKind::DebugStick,
        "instrument" => item == ItemKind::GoatHorn,
        "Recipes" => item == ItemKind::KnowledgeBook,
        "LodestonePos" | "LodestoneDimension" | "LodestoneTracked" => item == ItemKind::Compass,
        name if BUCKET_TAGS.contains(&name) => BUCKETS.contains(&item),
        _ => false,
    };
    kept || COMMON_TAGS.contains(&name)
}

/// The tags of a nested compound the fixer takes out of it.
fn nested_tags(name: &str, item: ItemKind) -> Option<&'static [&'static str]> {
    match name {
        "display" if item == ItemKind::FilledMap => Some(&MAP_DISPLAY_TAGS),
        "display" => Some(&DISPLAY_TAGS),
        "Fireworks" if item == ItemKind::FireworkRocket => Some(&FIREWORKS_TAGS),
        "Explosion" if item == ItemKind::FireworkStar => Some(&EXPLOSION_TAGS),
        _ => None,
    }
}

/// Appends the entries of `tag` no component takes, which become the stack's
/// `custom_data`, as the compound's bytes with the tags written where they
/// are. A nested compound the fixer empties is left out; `consumed` is the
/// names it took out of one. Whether any entry was written.
fn write_leftovers(
    bytes: &mut Vec<u8>,
    tag: &NbtCompound,
    item: ItemKind,
    consumed: Option<&[&str]>,
) -> bool {
    let mut scratch = Vec::new();
    let mut wrote = false;
    for (key, value) in tag.iter() {
        let name = key.to_str();
        let taken = match consumed {
            Some(consumed) => consumed.contains(&&*name),
            None => is_component_tag(&name, item),
        };
        if taken {
            continue;
        }
        match (
            value,
            consumed
                .is_none()
                .then(|| nested_tags(&name, item))
                .flatten(),
        ) {
            (NbtTag::Compound(inner), Some(nested)) => {
                let mark = bytes.len();
                push_header(bytes, COMPOUND_ID, key);
                if write_leftovers(bytes, inner, item, Some(nested)) {
                    bytes.push(END_ID);
                    wrote = true;
                } else {
                    bytes.truncate(mark);
                }
            }
            _ => {
                push_entry(bytes, &mut scratch, key, value);
                wrote = true;
            }
        }
    }
    wrote
}
