//! Components holding one plain value: durability, colours, names and what
//! a tooltip shows.

use pomme_protocol::codec::{DecodeResult, Reader};
use pomme_registry::builtin::DataComponentKind;
use simdnbt::owned::{NbtList, NbtTag};

use super::Component;
use super::codec::{
    Nbt, Text, compound_value, entry_value, id_enum, identifier, nbt_colors, nbt_flag, nbt_float,
    nbt_int, nbt_numbers, nbt_strings, parse_identifier, registry, string, write_bool, write_f32,
    write_i32, write_identifier, write_list, write_registry, write_var_i32,
};
use crate::hash::{Names, Record, Value};
use crate::{ItemNbtContext, ItemNbtFormat};

/// Declares a component that is one var-int, a `ByteBufCodecs.VAR_INT`.
macro_rules! var_int_component {
    ($(#[$meta:meta])* $name:ident, $field:ident, $range:expr) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name {
            pub $field: i32,
        }

        impl Component for $name {
            const KIND: DataComponentKind = DataComponentKind::$name;

            fn read(r: &mut Reader) -> DecodeResult<Self> {
                let $field = r.var_i32()?;
                Ok(Self { $field })
            }

            fn from_nbt(tag: &NbtTag, _: &ItemNbtContext) -> Option<Self> {
                let $field = nbt_int(tag).filter(|value| $range.contains(value))?;
                Some(Self { $field })
            }

            fn write(&self, buf: &mut Vec<u8>) {
                write_var_i32(buf, self.$field);
            }

            fn value(&self, _: &dyn Names) -> Option<Value> {
                Some(Value::Int(self.$field))
            }
        }
    };
}

var_int_component!(
    /// Vanilla `DataComponents.MAX_STACK_SIZE`: how many of the item a slot
    /// holds.
    MaxStackSize,
    count,
    1..=99
);
var_int_component!(
    /// Vanilla `DataComponents.DAMAGE`: the durability used up.
    Damage,
    amount,
    0..=i32::MAX
);
var_int_component!(
    /// Vanilla `DataComponents.MAX_DAMAGE`: the durability an item has.
    MaxDamage,
    amount,
    1..=i32::MAX
);

/// Vanilla `DataComponents.UNBREAKABLE`: a unit, the item never takes damage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unbreakable;

impl Component for Unbreakable {
    const KIND: DataComponentKind = DataComponentKind::Unbreakable;

    fn read(_: &mut Reader) -> DecodeResult<Self> {
        Ok(Self)
    }

    fn write(&self, _: &mut Vec<u8>) {}

    fn from_nbt(tag: &NbtTag, _: &ItemNbtContext) -> Option<Self> {
        matches!(tag, NbtTag::Compound(_)).then_some(Self)
    }

    /// `Unit.CODEC`: an empty map.
    fn value(&self, _: &dyn Names) -> Option<Value> {
        Some(Record::new().build())
    }
}

/// Declares a component that is one colour, a `ByteBufCodecs.INT`.
macro_rules! color_component {
    ($(#[$meta:meta])* $name:ident, $field:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name {
            pub $field: i32,
        }

        impl Component for $name {
            const KIND: DataComponentKind = DataComponentKind::$name;

            fn read(r: &mut Reader) -> DecodeResult<Self> {
                let $field = r.i32()?;
                Ok(Self { $field })
            }

            /// A bare number, or before 1.21.5 a compound holding it as `rgb`.
            fn from_nbt(tag: &NbtTag, _: &ItemNbtContext) -> Option<Self> {
                let $field = match tag {
                    NbtTag::Compound(compound) => nbt_int(compound.get("rgb")?)?,
                    tag => nbt_int(tag)?,
                };
                Some(Self { $field })
            }

            fn write(&self, buf: &mut Vec<u8>) {
                write_i32(buf, self.$field);
            }

            fn value(&self, _: &dyn Names) -> Option<Value> {
                Some(Value::Int(self.$field))
            }
        }
    };
}

color_component!(
    /// Vanilla `DyedItemColor`: the colour leather armour is dyed.
    DyedColor,
    rgb
);

id_enum!(
    /// Vanilla `Rarity`, which colours an item's name.
    Rarity {
        Common = 0, "common";
        Uncommon = 1, "uncommon";
        Rare = 2, "rare";
        Epic = 3, "epic";
    }
);

impl Component for Rarity {
    const KIND: DataComponentKind = DataComponentKind::Rarity;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Self::read_id(r)
    }

    fn from_nbt(tag: &NbtTag, _: &ItemNbtContext) -> Option<Self> {
        Self::from_name(&tag.string()?.to_str())
    }

    fn write(&self, buf: &mut Vec<u8>) {
        self.write_id(buf);
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        Some((*self).name_value())
    }
}

id_enum!(
    /// Vanilla `DyeColor`.
    DyeColor {
        White = 0, "white";
        Orange = 1, "orange";
        Magenta = 2, "magenta";
        LightBlue = 3, "light_blue";
        Yellow = 4, "yellow";
        Lime = 5, "lime";
        Pink = 6, "pink";
        Gray = 7, "gray";
        LightGray = 8, "light_gray";
        Cyan = 9, "cyan";
        Purple = 10, "purple";
        Blue = 11, "blue";
        Brown = 12, "brown";
        Green = 13, "green";
        Red = 14, "red";
        Black = 15, "black";
    }
);

/// Vanilla `DataComponents.DYE`: the colour an item dyes with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dye {
    pub color: DyeColor,
}

impl Component for Dye {
    const KIND: DataComponentKind = DataComponentKind::Dye;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        let color = DyeColor::read_id(r)?;
        Ok(Self { color })
    }

    fn from_nbt(tag: &NbtTag, _: &ItemNbtContext) -> Option<Self> {
        let color = DyeColor::from_name(&tag.string()?.to_str())?;
        Some(Self { color })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        self.color.write_id(buf);
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        Some(self.color.name_value())
    }
}

/// Declares a component that is one text.
macro_rules! text_component {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct $name {
            pub name: Text,
        }

        impl Component for $name {
            const KIND: DataComponentKind = DataComponentKind::$name;

            fn read(r: &mut Reader) -> DecodeResult<Self> {
                let name = Text::read(r)?;
                Ok(Self { name })
            }

            fn from_nbt(tag: &NbtTag, ctx: &ItemNbtContext) -> Option<Self> {
                let name = Text::from_nbt(tag, ctx.format)?;
                Some(Self { name })
            }

            fn write(&self, buf: &mut Vec<u8>) {
                self.name.write(buf);
            }

            fn value(&self, _: &dyn Names) -> Option<Value> {
                self.name.value()
            }
        }
    };
}

text_component!(
    /// Vanilla `DataComponents.CUSTOM_NAME`: the name a player gave the
    /// stack.
    CustomName
);
text_component!(
    /// Vanilla `DataComponents.ITEM_NAME`: the item's own name.
    ItemName
);

/// Vanilla `ItemLore`: the lines under an item's name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lore {
    pub lines: Vec<Text>,
}

impl Lore {
    /// `ItemLore.MAX_LINES`.
    const MAX_LINES: usize = 256;
}

impl Component for Lore {
    const KIND: DataComponentKind = DataComponentKind::Lore;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        let lines = r.list(Self::MAX_LINES, Text::read)?;
        Ok(Self { lines })
    }

    fn from_nbt(tag: &NbtTag, ctx: &ItemNbtContext) -> Option<Self> {
        let lines: Vec<_> = match tag.list()? {
            NbtList::Empty => Vec::new(),
            NbtList::String(lines) => lines
                .iter()
                .map(|line| Text::from_string(line, ctx.format))
                .collect::<Option<_>>()?,
            NbtList::Compound(lines) if ctx.format == ItemNbtFormat::Current => lines
                .iter()
                .map(Text::from_compound)
                .collect::<Option<_>>()?,
            _ => return None,
        };
        (lines.len() <= Self::MAX_LINES).then_some(Self { lines })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_list(buf, &self.lines, |buf, line| line.write(buf));
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        let lines = self.lines.iter().map(Text::value);
        Value::try_list(lines)
    }
}

/// Vanilla `CustomData`: a compound the game doesn't interpret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomData {
    pub nbt: Nbt,
}

impl CustomData {
    /// The compound `write` appends the entries of; `None` when it wrote none.
    pub(crate) fn from_entries(write: impl FnOnce(&mut Vec<u8>) -> bool) -> Option<Self> {
        Some(Self {
            nbt: Nbt::from_entries(write)?,
        })
    }
}

impl Component for CustomData {
    const KIND: DataComponentKind = DataComponentKind::CustomData;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        let nbt = Nbt::read(r)?;
        Ok(Self { nbt })
    }

    fn from_nbt(tag: &NbtTag, _: &ItemNbtContext) -> Option<Self> {
        matches!(tag, NbtTag::Compound(_)).then(|| Self { nbt: Nbt::new(tag) })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        self.nbt.write(buf);
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        Some(compound_value(&self.nbt.compound()?, None))
    }
}

/// Vanilla `TooltipDisplay`: whether the stack has a tooltip, and the
/// components left out of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TooltipDisplay {
    pub hide_tooltip: bool,
    pub hidden_components: Vec<DataComponentKind>,
}

impl Component for TooltipDisplay {
    const KIND: DataComponentKind = DataComponentKind::TooltipDisplay;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            hide_tooltip: r.bool()?,
            hidden_components: r.list(usize::MAX, registry)?,
        })
    }

    fn from_nbt(tag: &NbtTag, _: &ItemNbtContext) -> Option<Self> {
        let NbtTag::Compound(compound) = tag else {
            return None;
        };
        let mut hidden_components = Vec::new();
        if let Some(list) = compound.get("hidden_components") {
            for name in nbt_strings(list.list()?)? {
                let kind = DataComponentKind::try_from(&parse_identifier(&name.to_str())?).ok()?;
                if !hidden_components.contains(&kind) {
                    hidden_components.push(kind);
                }
            }
        }
        Some(Self {
            hide_tooltip: nbt_flag(compound, "hide_tooltip", false)?,
            hidden_components,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_bool(buf, self.hide_tooltip);
        write_list(buf, &self.hidden_components, write_registry);
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        let hidden = &self.hidden_components;
        Some(
            Record::new()
                .flag("hide_tooltip", self.hide_tooltip, false)
                .unless("hidden_components", hidden.is_empty(), || {
                    Value::list(hidden.iter().map(entry_value))
                })
                .build(),
        )
    }
}

/// Vanilla `DataComponents.ITEM_MODEL`: the id of the item definition
/// (`assets/<namespace>/items/<path>.json`) the stack draws with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemModel {
    pub id: pomme_registry::Identifier,
}

impl Component for ItemModel {
    const KIND: DataComponentKind = DataComponentKind::ItemModel;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self { id: identifier(r)? })
    }

    fn from_nbt(tag: &NbtTag, _: &ItemNbtContext) -> Option<Self> {
        Some(Self {
            id: parse_identifier(&tag.string()?.to_str())?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_identifier(buf, &self.id);
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        Some(Value::identifier(&self.id))
    }
}

/// Vanilla `CustomModelData`: the values an item model's selectors read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomModelData {
    pub floats: Vec<f32>,
    pub flags: Vec<bool>,
    pub strings: Vec<String>,
    pub colors: Vec<i32>,
}

impl Component for CustomModelData {
    const KIND: DataComponentKind = DataComponentKind::CustomModelData;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            floats: r.list(usize::MAX, Reader::f32)?,
            flags: r.list(usize::MAX, Reader::bool)?,
            strings: r.list(usize::MAX, string)?,
            colors: r.list(usize::MAX, Reader::i32)?,
        })
    }

    /// A bare number before 1.21.4, which is its one float.
    // TODO: `colors` also reads as a list of three floats,
    // `ExtraCodecs.RGB_COLOR_CODEC`.
    fn from_nbt(tag: &NbtTag, _: &ItemNbtContext) -> Option<Self> {
        let NbtTag::Compound(compound) = tag else {
            return Some(Self {
                floats: vec![nbt_float(tag)?],
                ..Self::default()
            });
        };
        let numbers = |key| -> Option<Box<dyn Iterator<Item = f64> + '_>> {
            match compound.get(key) {
                Some(tag) => nbt_numbers(tag.list()?),
                None => Some(Box::new(std::iter::empty())),
            }
        };
        let strings = match compound.get("strings") {
            Some(tag) => nbt_strings(tag.list()?)?,
            None => &[],
        };
        Some(Self {
            floats: numbers("floats")?.map(|value| value as f32).collect(),
            flags: numbers("flags")?.map(|value| value != 0.0).collect(),
            strings: strings.iter().map(|value| value.to_string()).collect(),
            colors: match compound.get("colors") {
                Some(tag) => nbt_colors(tag)?,
                None => Vec::new(),
            },
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_list(buf, &self.floats, |buf, v| write_f32(buf, *v));
        write_list(buf, &self.flags, |buf, v| write_bool(buf, *v));
        write_list(buf, &self.strings, |buf, v| {
            pomme_protocol::wire::write_utf(buf, v);
        });
        write_list(buf, &self.colors, |buf, v| write_i32(buf, *v));
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        let floats = || Value::list(self.floats.iter().map(|v| Value::Float(*v)));
        let flags = || Value::list(self.flags.iter().map(|v| Value::Bool(*v)));
        let strings = || Value::list(self.strings.iter().map(|v| Value::string(v)));
        let colors = || Value::list(self.colors.iter().map(|v| Value::Int(*v)));
        Some(
            Record::new()
                .unless("floats", self.floats.is_empty(), floats)
                .unless("flags", self.flags.is_empty(), flags)
                .unless("strings", self.strings.is_empty(), strings)
                .unless("colors", self.colors.is_empty(), colors)
                .build(),
        )
    }
}

/// Vanilla `DataComponents.ENCHANTMENT_GLINT_OVERRIDE`: whether the stack
/// shines whatever its enchantments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnchantmentGlintOverride {
    pub glint: bool,
}

impl Component for EnchantmentGlintOverride {
    const KIND: DataComponentKind = DataComponentKind::EnchantmentGlintOverride;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self { glint: r.bool()? })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_bool(buf, self.glint);
    }

    fn from_nbt(tag: &NbtTag, _: &ItemNbtContext) -> Option<Self> {
        Some(Self {
            glint: nbt_int(tag)? != 0,
        })
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        Some(Value::Bool(self.glint))
    }
}
