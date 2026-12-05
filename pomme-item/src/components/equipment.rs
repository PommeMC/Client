//! What an item does when worn or held: its slot, trim, attribute modifiers
//! and enchantments.

use std::fmt;

use pomme_protocol::codec::{DecodeResult, Reader};
use pomme_protocol::wire::write_varint;
use pomme_registry::builtin::{Attribute, DataComponentKind, EntityKind, SoundEvent};
use pomme_registry::data::{Enchantment, TrimMaterial, TrimPattern};
use pomme_registry::{Holder, HolderSet, Identifier};
use simdnbt::owned::{NbtList, NbtTag};

use super::Component;
use super::codec::{
    Sound, Text, data_entry_value, entries_value, entry_value, holder, holder_set, id_enum,
    identifier, nbt_builtin, nbt_data_entry, nbt_double, nbt_flag, nbt_holder, nbt_holder_set,
    nbt_identifier, nbt_int, nbt_optional, nbt_or, nbt_sound, registry, sound, sound_value,
    write_bool, write_holder, write_holder_set, write_identifier, write_list, write_optional,
    write_registry, write_sound, write_var_i32,
};
use crate::hash::{Names, Record, Value};
use crate::{ItemNbtContext, ItemNbtFormat};

id_enum!(
    /// Vanilla `EquipmentSlot`, in declaration order with each slot's
    /// network id.
    EquipmentSlot {
        Mainhand = 0, "mainhand";
        Offhand = 5, "offhand";
        Feet = 1, "feet";
        Legs = 2, "legs";
        Chest = 3, "chest";
        Head = 4, "head";
        Body = 6, "body";
        Saddle = 7, "saddle";
    }
);

impl EquipmentSlot {
    /// `EquipmentSlot.VALUES.get`: a slot by its place in the declaration,
    /// which is how the equipment packet numbers them.
    pub fn from_byte(ordinal: u8) -> Option<Self> {
        Self::ALL.get(usize::from(ordinal)).copied()
    }
}

impl fmt::Display for EquipmentSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

id_enum!(
    /// Vanilla `EquipmentSlotGroup`: the slots an attribute modifier applies
    /// in.
    EquipmentSlotGroup {
        Any = 0, "any";
        Mainhand = 1, "mainhand";
        Offhand = 2, "offhand";
        Hand = 3, "hand";
        Feet = 4, "feet";
        Legs = 5, "legs";
        Chest = 6, "chest";
        Head = 7, "head";
        Armor = 8, "armor";
        Body = 9, "body";
        Saddle = 10, "saddle";
    }
);

/// Vanilla `Equippable`: the slot an item is worn in and how it behaves
/// there.
#[derive(Clone, Debug, PartialEq)]
pub struct Equippable {
    pub slot: EquipmentSlot,
    pub equip_sound: Sound,
    pub asset_id: Option<Identifier>,
    pub camera_overlay: Option<Identifier>,
    pub allowed_entities: Option<HolderSet<EntityKind, Identifier>>,
    pub dispensable: bool,
    pub swappable: bool,
    pub damage_on_hurt: bool,
    pub equip_on_interact: bool,
    pub can_be_sheared: bool,
    pub shearing_sound: Sound,
}

impl Component for Equippable {
    const KIND: DataComponentKind = DataComponentKind::Equippable;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            slot: EquipmentSlot::read_id(r)?,
            equip_sound: sound(r)?,
            asset_id: r.optional(identifier)?,
            camera_overlay: r.optional(identifier)?,
            allowed_entities: r.optional(holder_set)?,
            dispensable: r.bool()?,
            swappable: r.bool()?,
            damage_on_hurt: r.bool()?,
            equip_on_interact: r.bool()?,
            can_be_sheared: r.bool()?,
            shearing_sound: sound(r)?,
        })
    }

    fn from_nbt(tag: &NbtTag, _: &ItemNbtContext) -> Option<Self> {
        let NbtTag::Compound(compound) = tag else {
            return None;
        };
        let sound = |key, default| match compound.get(key) {
            Some(tag) => nbt_sound(tag),
            None => Some(Holder::Reference(default)),
        };
        Some(Self {
            slot: EquipmentSlot::from_name(&compound.string("slot")?.to_str())?,
            equip_sound: sound("equip_sound", SoundEvent::ItemArmorEquipGeneric)?,
            asset_id: nbt_optional(compound, "asset_id", nbt_identifier)?,
            camera_overlay: nbt_optional(compound, "camera_overlay", nbt_identifier)?,
            allowed_entities: nbt_optional(compound, "allowed_entities", nbt_holder_set)?,
            dispensable: nbt_flag(compound, "dispensable", true)?,
            swappable: nbt_flag(compound, "swappable", true)?,
            damage_on_hurt: nbt_flag(compound, "damage_on_hurt", true)?,
            equip_on_interact: nbt_flag(compound, "equip_on_interact", false)?,
            can_be_sheared: nbt_flag(compound, "can_be_sheared", false)?,
            shearing_sound: sound("shearing_sound", SoundEvent::ItemShearsSnip)?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        self.slot.write_id(buf);
        write_sound(buf, &self.equip_sound);
        write_optional(buf, &self.asset_id, write_identifier);
        write_optional(buf, &self.camera_overlay, write_identifier);
        write_optional(buf, &self.allowed_entities, write_holder_set);
        for flag in [
            self.dispensable,
            self.swappable,
            self.damage_on_hurt,
            self.equip_on_interact,
            self.can_be_sheared,
        ] {
            write_bool(buf, flag);
        }
        write_sound(buf, &self.shearing_sound);
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        let sound = |sound: &Sound, default| *sound == Holder::Reference(default);
        let entities = self.allowed_entities.as_ref().map(entries_value);
        Some(
            Record::new()
                .field("slot", self.slot.name_value())
                .unless(
                    "equip_sound",
                    sound(&self.equip_sound, SoundEvent::ItemArmorEquipGeneric),
                    || sound_value(&self.equip_sound),
                )
                .optional("asset_id", self.asset_id.as_ref().map(Value::identifier))
                .optional(
                    "camera_overlay",
                    self.camera_overlay.as_ref().map(Value::identifier),
                )
                .optional("allowed_entities", entities)
                .flag("dispensable", self.dispensable, true)
                .flag("swappable", self.swappable, true)
                .flag("damage_on_hurt", self.damage_on_hurt, true)
                .flag("equip_on_interact", self.equip_on_interact, false)
                .flag("can_be_sheared", self.can_be_sheared, false)
                .unless(
                    "shearing_sound",
                    sound(&self.shearing_sound, SoundEvent::ItemShearsSnip),
                    || sound_value(&self.shearing_sound),
                )
                .build(),
        )
    }
}

/// Vanilla `TrimMaterial` sent in place of a registry entry: the palette its
/// trim is coloured from, and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectTrimMaterial {
    pub palette_id: Identifier,
    pub description: Text,
}

/// `TrimMaterial.STREAM_CODEC`.
pub type TrimMaterialHolder = Holder<TrimMaterial, DirectTrimMaterial>;

fn trim_material(r: &mut Reader) -> DecodeResult<TrimMaterialHolder> {
    holder(r, |r| {
        Ok(DirectTrimMaterial {
            palette_id: identifier(r)?,
            description: Text::read(r)?,
        })
    })
}

/// `TrimMaterial.CODEC`: a registered material's name, or the one sent in
/// its place as a record.
fn trim_material_value(material: &TrimMaterialHolder, names: &dyn Names) -> Option<Value> {
    let direct = match material {
        Holder::Reference(entry) => return data_entry_value(entry, names),
        Holder::Direct(direct) => direct,
    };
    Some(
        Record::new()
            .field("palette_id", Value::identifier(&direct.palette_id))
            .field("description", direct.description.value()?)
            .build(),
    )
}

/// `TrimMaterial.CODEC`.
fn nbt_trim_material(tag: &NbtTag, ctx: &ItemNbtContext) -> Option<TrimMaterialHolder> {
    nbt_holder(tag, ctx.names, |material| {
        Some(DirectTrimMaterial {
            palette_id: nbt_identifier(material.get("palette_id")?)?,
            description: Text::from_nbt(material.get("description")?, ctx.format)?,
        })
    })
}

fn write_trim_material(buf: &mut Vec<u8>, material: &TrimMaterialHolder) {
    write_holder(buf, material, |buf, direct| {
        write_identifier(buf, &direct.palette_id);
        direct.description.write(buf);
    });
}

/// Vanilla `TrimPattern` sent in place of a registry entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectTrimPattern {
    pub asset_id: Identifier,
    pub description: Text,
    pub decal: bool,
}

/// `TrimPattern.STREAM_CODEC`.
pub type TrimPatternHolder = Holder<TrimPattern, DirectTrimPattern>;

/// Vanilla `ArmorTrim`: the material and pattern armour is trimmed with.
#[derive(Clone, Debug, PartialEq)]
pub struct Trim {
    pub material: TrimMaterialHolder,
    pub pattern: TrimPatternHolder,
}

impl Component for Trim {
    const KIND: DataComponentKind = DataComponentKind::Trim;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        let material = trim_material(r)?;
        let pattern = holder(r, |r| {
            Ok(DirectTrimPattern {
                asset_id: identifier(r)?,
                description: Text::read(r)?,
                decal: r.bool()?,
            })
        })?;
        Ok(Self { material, pattern })
    }

    fn from_nbt(tag: &NbtTag, ctx: &ItemNbtContext) -> Option<Self> {
        let NbtTag::Compound(compound) = tag else {
            return None;
        };
        let material = nbt_trim_material(compound.get("material")?, ctx)?;
        let pattern = nbt_holder(compound.get("pattern")?, ctx.names, |pattern| {
            Some(DirectTrimPattern {
                asset_id: nbt_identifier(pattern.get("asset_id")?)?,
                description: Text::from_nbt(pattern.get("description")?, ctx.format)?,
                decal: nbt_flag(pattern, "decal", false)?,
            })
        })?;
        Some(Self { material, pattern })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_trim_material(buf, &self.material);
        write_holder(buf, &self.pattern, |buf, direct| {
            write_identifier(buf, &direct.asset_id);
            direct.description.write(buf);
            write_bool(buf, direct.decal);
        });
    }

    fn value(&self, names: &dyn Names) -> Option<Value> {
        let pattern = match &self.pattern {
            Holder::Reference(entry) => data_entry_value(entry, names)?,
            Holder::Direct(direct) => Record::new()
                .field("asset_id", Value::identifier(&direct.asset_id))
                .field("description", direct.description.value()?)
                .field("decal", Value::Bool(direct.decal))
                .build(),
        };
        Some(
            Record::new()
                .field("material", trim_material_value(&self.material, names)?)
                .field("pattern", pattern)
                .build(),
        )
    }
}

/// Vanilla `ProvidesTrimMaterial`: the material an item trims armour with.
#[derive(Clone, Debug, PartialEq)]
pub struct ProvidesTrimMaterial {
    pub value: TrimMaterialHolder,
}

impl Component for ProvidesTrimMaterial {
    const KIND: DataComponentKind = DataComponentKind::ProvidesTrimMaterial;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        let value = trim_material(r)?;
        Ok(Self { value })
    }

    fn from_nbt(tag: &NbtTag, ctx: &ItemNbtContext) -> Option<Self> {
        let value = nbt_trim_material(tag, ctx)?;
        Some(Self { value })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_trim_material(buf, &self.value);
    }

    fn value(&self, names: &dyn Names) -> Option<Value> {
        trim_material_value(&self.value, names)
    }
}

id_enum!(
    /// Vanilla `AttributeModifier.Operation`.
    AttributeModifierOperation {
        AddValue = 0, "add_value";
        AddMultipliedBase = 1, "add_multiplied_base";
        AddMultipliedTotal = 2, "add_multiplied_total";
    }
);

/// Vanilla `AttributeModifier`.
#[derive(Clone, Debug, PartialEq)]
pub struct AttributeModifier {
    pub id: Identifier,
    pub amount: f64,
    pub operation: AttributeModifierOperation,
}

/// Vanilla `ItemAttributeModifiers.Display`: how a modifier's tooltip line
/// is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AttributeModifierDisplay {
    Default,
    Hidden,
    Override { text: Text },
}

impl AttributeModifierDisplay {
    /// `ItemAttributeModifiers.Display.CODEC`: the type's own fields beside
    /// its name.
    fn from_nbt(tag: &NbtTag, ctx: &ItemNbtContext) -> Option<Self> {
        let NbtTag::Compound(display) = tag else {
            return None;
        };
        match &*display.string("type")?.to_str() {
            "default" => Some(Self::Default),
            "hidden" => Some(Self::Hidden),
            "override" => Some(Self::Override {
                text: Text::from_nbt(display.get("value")?, ctx.format)?,
            }),
            _ => None,
        }
    }
}

/// Vanilla `ItemAttributeModifiers.Entry`.
#[derive(Clone, Debug, PartialEq)]
pub struct AttributeModifiersEntry {
    pub kind: Attribute,
    pub modifier: AttributeModifier,
    pub slot: EquipmentSlotGroup,
    pub display: AttributeModifierDisplay,
}

/// Vanilla `ItemAttributeModifiers`: the attribute modifiers an item grants
/// in its slots.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AttributeModifiers {
    pub modifiers: Vec<AttributeModifiersEntry>,
}

impl Component for AttributeModifiers {
    const KIND: DataComponentKind = DataComponentKind::AttributeModifiers;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        let modifiers = r.list(usize::MAX, |r| {
            Ok(AttributeModifiersEntry {
                kind: registry(r)?,
                modifier: AttributeModifier {
                    id: identifier(r)?,
                    amount: r.f64()?,
                    operation: AttributeModifierOperation::read_id(r)?,
                },
                slot: EquipmentSlotGroup::read_id(r)?,
                // `Display.Type` by id, out of range reading as the first.
                display: match r.varint()? {
                    1 => AttributeModifierDisplay::Hidden,
                    2 => AttributeModifierDisplay::Override {
                        text: Text::read(r)?,
                    },
                    _ => AttributeModifierDisplay::Default,
                },
            })
        })?;
        Ok(Self { modifiers })
    }

    fn from_nbt(tag: &NbtTag, ctx: &ItemNbtContext) -> Option<Self> {
        let entries = match tag.list()? {
            NbtList::Compound(entries) => entries.as_slice(),
            NbtList::Empty => &[],
            _ => return None,
        };
        let modifiers = entries.iter().map(|entry| {
            Some(AttributeModifiersEntry {
                kind: nbt_builtin(&entry.string("type")?.to_str())?,
                modifier: AttributeModifier {
                    id: nbt_identifier(entry.get("id")?)?,
                    amount: nbt_double(entry.get("amount")?)?,
                    operation: AttributeModifierOperation::from_name(
                        &entry.string("operation")?.to_str(),
                    )?,
                },
                slot: nbt_or(entry, "slot", EquipmentSlotGroup::Any, |tag| {
                    EquipmentSlotGroup::from_name(&tag.string()?.to_str())
                })?,
                display: nbt_or(entry, "display", AttributeModifierDisplay::Default, |tag| {
                    AttributeModifierDisplay::from_nbt(tag, ctx)
                })?,
            })
        });
        Some(Self {
            modifiers: modifiers.collect::<Option<_>>()?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_list(buf, &self.modifiers, |buf, entry| {
            write_registry(buf, &entry.kind);
            write_identifier(buf, &entry.modifier.id);
            buf.extend_from_slice(&entry.modifier.amount.to_be_bytes());
            entry.modifier.operation.write_id(buf);
            entry.slot.write_id(buf);
            match &entry.display {
                AttributeModifierDisplay::Default => write_varint(buf, 0),
                AttributeModifierDisplay::Hidden => write_varint(buf, 1),
                AttributeModifierDisplay::Override { text } => {
                    write_varint(buf, 2);
                    text.write(buf);
                }
            }
        });
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        let entries = self.modifiers.iter().map(|entry| {
            let display = match &entry.display {
                AttributeModifierDisplay::Default => None,
                AttributeModifierDisplay::Hidden => {
                    Some(Record::new().field("type", Value::string("hidden")))
                }
                AttributeModifierDisplay::Override { text } => Some(
                    Record::new()
                        .field("type", Value::string("override"))
                        .field("value", text.value()?),
                ),
            };
            Some(
                Record::new()
                    .field("type", entry_value(&entry.kind))
                    .field("id", Value::identifier(&entry.modifier.id))
                    .field("amount", Value::Double(entry.modifier.amount))
                    .field("operation", entry.modifier.operation.name_value())
                    .unless("slot", entry.slot == EquipmentSlotGroup::Any, || {
                        entry.slot.name_value()
                    })
                    .optional("display", display.map(Record::build))
                    .build(),
            )
        });
        Value::try_list(entries)
    }
}

/// `ItemEnchantments.LEVEL_CODEC`.
const ENCHANTMENT_LEVELS: std::ops::RangeInclusive<i32> = 1..=255;

/// Declares a component that is `ItemEnchantments`: each enchantment with
/// its level, in the order sent.
macro_rules! enchantments_component {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq, Eq)]
        pub struct $name {
            pub levels: Vec<(Enchantment, i32)>,
        }

        impl $name {
            /// `ItemEnchantments.getLevel`: zero for one that isn't there.
            pub fn level(&self, enchantment: Enchantment) -> i32 {
                self.levels
                    .iter()
                    .find(|(kind, _)| *kind == enchantment)
                    .map_or(0, |(_, level)| *level)
            }

            pub fn is_empty(&self) -> bool {
                self.levels.is_empty()
            }
        }

        impl Component for $name {
            const KIND: DataComponentKind = DataComponentKind::$name;

            fn read(r: &mut Reader) -> DecodeResult<Self> {
                let levels = r.list(usize::MAX, |r| Ok((registry(r)?, r.var_i32()?)))?;
                Ok(Self { levels })
            }

            /// `ItemEnchantments.CODEC`; before 1.21.5 the map sits under
            /// `levels`.
            fn from_nbt(tag: &NbtTag, ctx: &ItemNbtContext) -> Option<Self> {
                let NbtTag::Compound(map) = tag else {
                    return None;
                };
                let map = match (ctx.format, map.compound("levels")) {
                    (ItemNbtFormat::Current, _) | (_, None) => map,
                    (_, Some(levels)) => levels,
                };
                let levels = map.iter().map(|(name, level)| {
                    let level = nbt_int(level).filter(|level| ENCHANTMENT_LEVELS.contains(level))?;
                    Some((nbt_data_entry(&name.to_str(), ctx.names)?, level))
                });
                Some(Self {
                    levels: levels.collect::<Option<_>>()?,
                })
            }

            fn write(&self, buf: &mut Vec<u8>) {
                write_list(buf, &self.levels, |buf, (enchantment, level)| {
                    write_registry(buf, enchantment);
                    write_var_i32(buf, *level);
                });
            }

            fn value(&self, names: &dyn Names) -> Option<Value> {
                let levels = self.levels.iter().map(|(enchantment, level)| {
                    Some((data_entry_value(enchantment, names)?, Value::Int(*level)))
                });
                Some(Value::Map(levels.collect::<Option<_>>()?))
            }
        }
    };
}

enchantments_component!(
    /// Vanilla `DataComponents.ENCHANTMENTS`: the enchantments on an item.
    Enchantments
);
enchantments_component!(
    /// Vanilla `DataComponents.STORED_ENCHANTMENTS`: the enchantments an
    /// enchanted book holds.
    StoredEnchantments
);
