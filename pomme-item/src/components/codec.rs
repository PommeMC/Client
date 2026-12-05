//! The codecs components share, each ported from the `ByteBufCodecs` or
//! `STREAM_CODEC` it names.

use std::io::Cursor;

use pomme_protocol::codec::{DecodeResult, Reader};
use pomme_protocol::wire::{write_utf, write_varint};
use pomme_registry::builtin::SoundEvent;
use pomme_registry::identifier::valid_chars;
use pomme_registry::{DataRegistry, Holder, HolderSet, Identifier, Registry};
use pomme_text::{Component as TextComponent, json_to_nbt};
use simdnbt::owned::{NbtCompound, NbtList, NbtTag};
use simdnbt::{Mutf8Str, Mutf8String};

use crate::ItemNbtFormat;
use crate::hash::{Names, Record, Value};

/// An enum sent by an `idMapper` over `ByIdMap.continuous(.., ZERO)`: its
/// variants with their ids and serialized names, an id out of range reading
/// as the one with id 0, which is listed first.
macro_rules! id_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $id:literal, $text:literal;)* }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $($variant,)*
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            pub fn from_id(id: u32) -> Self {
                match id {
                    $($id => Self::$variant,)*
                    _ => Self::ALL[0],
                }
            }

            pub fn id(self) -> u32 {
                match self {
                    $(Self::$variant => $id,)*
                }
            }

            /// The variant `CODEC` reads from `name`.
            pub fn from_name(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|variant| variant.name() == name)
            }

            /// `getSerializedName`, which the enum's `CODEC` writes.
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)*
                }
            }

            pub(crate) fn name_value(self) -> $crate::hash::Value {
                $crate::hash::Value::string(self.name())
            }

            pub(crate) fn read_id(
                r: &mut pomme_protocol::codec::Reader,
            ) -> pomme_protocol::codec::DecodeResult<Self> {
                r.varint().map(Self::from_id)
            }

            pub(crate) fn write_id(self, buf: &mut Vec<u8>) {
                pomme_protocol::wire::write_varint(buf, self.id());
            }
        }
    };
}
pub(crate) use id_enum;

/// `ByteBufCodecs.registry`: an entry by id.
pub(crate) fn registry<R: Registry>(r: &mut Reader) -> DecodeResult<R> {
    let id = r.varint()?;
    R::from_u32(id).ok_or_else(|| r.error("unknown registry entry"))
}

pub(crate) fn write_registry<R: Registry>(buf: &mut Vec<u8>, entry: &R) {
    write_varint(buf, entry.to_u32());
}

/// `Codec.INT` through `NbtOps`: any number, cut to an int.
pub(crate) fn nbt_int(tag: &NbtTag) -> Option<i32> {
    Some(match tag {
        NbtTag::Byte(v) => i32::from(*v),
        NbtTag::Short(v) => i32::from(*v),
        NbtTag::Int(v) => *v,
        NbtTag::Long(v) => *v as i32,
        NbtTag::Float(v) => *v as i32,
        NbtTag::Double(v) => *v as i32,
        _ => return None,
    })
}

/// The numbers of a list, as `NbtOps` reads any numeric list; `None` when it
/// holds something else.
pub(crate) fn nbt_numbers(list: &NbtList) -> Option<Box<dyn Iterator<Item = f64> + '_>> {
    fn of<'a, T: Copy + 'a>(
        values: &'a [T],
        number: fn(T) -> f64,
    ) -> Option<Box<dyn Iterator<Item = f64> + 'a>> {
        Some(Box::new(values.iter().map(move |value| number(*value))))
    }
    match list {
        NbtList::Empty => of::<i8>(&[], f64::from),
        NbtList::Byte(values) => of(values, f64::from),
        NbtList::Short(values) => of(values, f64::from),
        NbtList::Int(values) => of(values, f64::from),
        NbtList::Long(values) => of(values, |value| value as f64),
        NbtList::Float(values) => of(values, f64::from),
        NbtList::Double(values) => of(values, |value| value),
        _ => None,
    }
}

/// The strings of a list; `None` when it holds something else.
pub(crate) fn nbt_strings(list: &NbtList) -> Option<&[Mutf8String]> {
    match list {
        NbtList::Empty => Some(&[]),
        NbtList::String(values) => Some(values),
        _ => None,
    }
}

/// `Codec.DOUBLE` through `NbtOps`: any number, as a double.
pub(crate) fn nbt_double(tag: &NbtTag) -> Option<f64> {
    Some(match tag {
        NbtTag::Byte(v) => f64::from(*v),
        NbtTag::Short(v) => f64::from(*v),
        NbtTag::Int(v) => f64::from(*v),
        NbtTag::Long(v) => *v as f64,
        NbtTag::Float(v) => f64::from(*v),
        NbtTag::Double(v) => *v,
        _ => return None,
    })
}

/// `Codec.FLOAT` through `NbtOps`: any number, as a float.
pub(crate) fn nbt_float(tag: &NbtTag) -> Option<f32> {
    Some(match tag {
        NbtTag::Byte(v) => f32::from(*v),
        NbtTag::Short(v) => f32::from(*v),
        NbtTag::Int(v) => *v as f32,
        NbtTag::Long(v) => *v as f32,
        NbtTag::Float(v) => *v,
        NbtTag::Double(v) => *v as f32,
        _ => return None,
    })
}

/// `ExtraCodecs.RGB_COLOR_CODEC`'s list form: three channels from zero to
/// one.
fn nbt_rgb(list: &NbtList) -> Option<i32> {
    let mut channels = nbt_numbers(list)?;
    let mut channel = || Some((channels.next()? as f32 * 255.0).floor() as i32);
    let (red, green, blue) = (channel()?, channel()?, channel()?);
    channels
        .next()
        .is_none()
        .then_some(0xff << 24 | red << 16 | green << 8 | blue)
}

/// `ExtraCodecs.RGB_COLOR_CODEC.listOf()`: a list of numbers, or of vectors.
pub(crate) fn nbt_colors(tag: &NbtTag) -> Option<Vec<i32>> {
    match tag.list()? {
        NbtList::List(vectors) => vectors.iter().map(nbt_rgb).collect(),
        list => Some(nbt_numbers(list)?.map(|color| color as i32).collect()),
    }
}

/// `Codec.INT.listOf()`.
pub(crate) fn nbt_color_ints(tag: &NbtTag) -> Option<Vec<i32>> {
    match tag {
        NbtTag::IntArray(colors) => Some(colors.clone()),
        tag => Some(
            nbt_numbers(tag.list()?)?
                .map(|color| color as i32)
                .collect(),
        ),
    }
}

/// An optional field: `Some(None)` when missing, `None` when `read` rejects
/// what is there.
pub(crate) fn nbt_optional<T>(
    compound: &NbtCompound,
    key: &str,
    read: impl FnOnce(&NbtTag) -> Option<T>,
) -> Option<Option<T>> {
    compound
        .get(key)
        .map(read)
        .map_or(Some(None), |value| value.map(Some))
}

/// A field `read` reads, `default` when missing.
pub(crate) fn nbt_or<T>(
    compound: &NbtCompound,
    key: &str,
    default: T,
    read: impl FnOnce(&NbtTag) -> Option<T>,
) -> Option<T> {
    nbt_optional(compound, key, read).map(|value| value.unwrap_or(default))
}

/// A float field of the range `allowed`, `default` when missing.
pub(crate) fn nbt_float_or(
    compound: &NbtCompound,
    key: &str,
    default: f32,
    allowed: impl Fn(f32) -> bool,
) -> Option<f32> {
    nbt_or(compound, key, default, |tag| {
        nbt_float(tag).filter(|value| allowed(*value))
    })
}

/// `ExtraCodecs.NON_NEGATIVE_INT` field, `default` when missing.
pub(crate) fn nbt_count_or(compound: &NbtCompound, key: &str, default: i32) -> Option<i32> {
    nbt_or(compound, key, default, |tag| {
        nbt_int(tag).filter(|value| *value >= 0)
    })
}

/// A boolean field, `default` when missing.
pub(crate) fn nbt_flag(compound: &NbtCompound, key: &str, default: bool) -> Option<bool> {
    nbt_optional(compound, key, |tag| Some(nbt_int(tag)? != 0)).map(|flag| flag.unwrap_or(default))
}

pub(crate) fn nbt_identifier(tag: &NbtTag) -> Option<Identifier> {
    parse_identifier(&tag.string()?.to_str())
}

/// A built-in registry's entry by name.
pub(crate) fn nbt_builtin<R>(name: &str) -> Option<R>
where
    for<'a> R: TryFrom<&'a Identifier>,
{
    R::try_from(&parse_identifier(name)?).ok()
}

/// An entry of a registry the server sends, by the name `names` numbers.
pub(crate) fn nbt_data_entry<R: DataRegistry>(name: &str, names: &dyn Names) -> Option<R> {
    R::from_u32(names.id(R::NAME, &parse_identifier(name)?)?)
}

/// `RegistryCodecs.holder`: an entry's name, or the value in its place.
pub(crate) fn nbt_holder<R: DataRegistry, D>(
    tag: &NbtTag,
    names: &dyn Names,
    direct: impl FnOnce(&NbtCompound) -> Option<D>,
) -> Option<Holder<R, D>> {
    match tag {
        NbtTag::String(name) => nbt_data_entry(&name.to_str(), names).map(Holder::Reference),
        NbtTag::Compound(compound) => direct(compound).map(Holder::Direct),
        _ => None,
    }
}

/// `SoundEvent.CODEC`.
pub(crate) fn nbt_sound(tag: &NbtTag) -> Option<Sound> {
    match tag {
        NbtTag::String(name) => nbt_builtin(&name.to_str()).map(Holder::Reference),
        NbtTag::Compound(compound) => Some(Holder::Direct(CustomSound {
            location: nbt_identifier(compound.get("sound_id")?)?,
            fixed_range: compound.get("range").and_then(nbt_float),
        })),
        _ => None,
    }
}

/// `RegistryCodecs.holderSet` over a built-in registry: a tag as `#name`,
/// an entry, or a list of them.
pub(crate) fn nbt_holder_set<R>(tag: &NbtTag) -> Option<HolderSet<R, Identifier>>
where
    for<'a> R: TryFrom<&'a Identifier>,
{
    nbt_entries_set(tag, nbt_builtin)
}

/// `RegistryCodecs.holderSet` over a registry the server sends.
pub(crate) fn nbt_data_holder_set<R: DataRegistry>(
    tag: &NbtTag,
    names: &dyn Names,
) -> Option<HolderSet<R, Identifier>> {
    nbt_entries_set(tag, |name| nbt_data_entry(name, names))
}

fn nbt_entries_set<R>(
    tag: &NbtTag,
    entry: impl Fn(&str) -> Option<R>,
) -> Option<HolderSet<R, Identifier>> {
    match tag {
        NbtTag::String(name) => {
            let name = name.to_str();
            Some(match name.strip_prefix('#') {
                Some(key) => HolderSet::Named {
                    key: parse_identifier(key)?,
                    contents: Vec::new(),
                },
                None => HolderSet::Direct {
                    contents: vec![entry(&name)?],
                },
            })
        }
        NbtTag::List(list) => Some(HolderSet::Direct {
            contents: nbt_strings(list)?
                .iter()
                .map(|name| entry(&name.to_str()))
                .collect::<Option<_>>()?,
        }),
        _ => None,
    }
}

/// `Identifier.CODEC`: `None` for one with characters it doesn't allow.
pub(crate) fn parse_identifier(text: &str) -> Option<Identifier> {
    let id = Identifier::new(text);
    (valid_chars(id.namespace(), false) && valid_chars(id.path(), true)).then_some(id)
}

/// `Identifier.STREAM_CODEC`.
pub(crate) fn identifier(r: &mut Reader) -> DecodeResult<Identifier> {
    r.identifier().map(Identifier::new)
}

pub(crate) fn write_identifier(buf: &mut Vec<u8>, id: &Identifier) {
    write_utf(buf, &id.to_string());
}

pub(crate) fn string(r: &mut Reader) -> DecodeResult<String> {
    r.utf(pomme_protocol::codec::MAX_STRING_LENGTH)
        .map(str::to_owned)
}

pub(crate) fn write_bool(buf: &mut Vec<u8>, value: bool) {
    buf.push(u8::from(value));
}

pub(crate) fn write_f32(buf: &mut Vec<u8>, value: f32) {
    buf.extend_from_slice(&value.to_be_bytes());
}

pub(crate) fn write_i32(buf: &mut Vec<u8>, value: i32) {
    buf.extend_from_slice(&value.to_be_bytes());
}

pub(crate) fn write_var_i32(buf: &mut Vec<u8>, value: i32) {
    write_varint(buf, value as u32);
}

/// `ByteBufCodecs.optional`: whether there is a value, then the value.
pub(crate) fn write_optional<T>(
    buf: &mut Vec<u8>,
    value: &Option<T>,
    write: impl FnOnce(&mut Vec<u8>, &T),
) {
    write_bool(buf, value.is_some());
    if let Some(value) = value {
        write(buf, value);
    }
}

/// `ByteBufCodecs.collection`: a count, then each element.
pub(crate) fn write_list<T>(
    buf: &mut Vec<u8>,
    values: &[T],
    mut write: impl FnMut(&mut Vec<u8>, &T),
) {
    write_varint(buf, values.len() as u32);
    for value in values {
        write(buf, value);
    }
}

/// `ByteBufCodecs.holder`: zero and a value sent in the entry's place, else
/// the entry's id plus one.
pub(crate) fn holder<R: Registry, D>(
    r: &mut Reader,
    direct: impl FnOnce(&mut Reader) -> DecodeResult<D>,
) -> DecodeResult<Holder<R, D>> {
    match r.varint()? {
        0 => direct(r).map(Holder::Direct),
        id => R::from_u32(id - 1)
            .map(Holder::Reference)
            .ok_or_else(|| r.error("unknown registry entry")),
    }
}

pub(crate) fn write_holder<R: Registry, D>(
    buf: &mut Vec<u8>,
    holder: &Holder<R, D>,
    direct: impl FnOnce(&mut Vec<u8>, &D),
) {
    match holder {
        Holder::Reference(entry) => write_varint(buf, entry.to_u32() + 1),
        Holder::Direct(value) => {
            write_varint(buf, 0);
            direct(buf, value);
        }
    }
}

/// A built-in registry's entry in a `CODEC`: its name.
pub(crate) fn entry_value<R: Copy + Into<Identifier>>(entry: &R) -> Value {
    Value::identifier(&(*entry).into())
}

/// An entry of a registry the server sends, by the name `names` has for it.
pub(crate) fn data_entry_value<R: DataRegistry>(entry: &R, names: &dyn Names) -> Option<Value> {
    let name = names.name(R::NAME, entry.protocol_id())?;
    Some(Value::identifier(&name))
}

/// `RegistryCodecs.homogeneousList`: a tag as `#name`, one entry as itself,
/// and any other number as a list.
pub(crate) fn holder_set_value<R>(
    set: &HolderSet<R, Identifier>,
    entry: impl Fn(&R) -> Option<Value>,
) -> Option<Value> {
    match set {
        HolderSet::Named { key, .. } => Some(Value::string(&format!("#{key}"))),
        HolderSet::Direct { contents } => match contents.as_slice() {
            [only] => entry(only),
            entries => Value::try_list(entries.iter().map(&entry)),
        },
    }
}

/// `holder_set_value` over a built-in registry.
pub(crate) fn entries_value<R: Copy + Into<Identifier>>(set: &HolderSet<R, Identifier>) -> Value {
    holder_set_value(set, |entry| Some(entry_value(entry))).expect("built-in entries have names")
}

/// `ByteBufCodecs.holderSet`: zero and a tag's name, else a count plus one
/// and that many entries.
pub(crate) fn holder_set<R: Registry>(r: &mut Reader) -> DecodeResult<HolderSet<R, Identifier>> {
    match r.varint()? {
        0 => Ok(HolderSet::Named {
            key: identifier(r)?,
            contents: Vec::new(),
        }),
        n => {
            let n = r.len_of(n as usize - 1)?;
            let contents = (0..n).map(|_| registry(r)).collect::<DecodeResult<_>>()?;
            Ok(HolderSet::Direct { contents })
        }
    }
}

pub(crate) fn write_holder_set<R: Registry>(buf: &mut Vec<u8>, set: &HolderSet<R, Identifier>) {
    match set {
        HolderSet::Named { key, .. } => {
            write_varint(buf, 0);
            write_identifier(buf, key);
        }
        HolderSet::Direct { contents } => {
            write_varint(buf, contents.len() as u32 + 1);
            for entry in contents {
                write_registry(buf, entry);
            }
        }
    }
}

/// Vanilla `SoundEvent` when it isn't a registry entry: a sound file's
/// location and the range it carries, if fixed.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomSound {
    pub location: Identifier,
    pub fixed_range: Option<f32>,
}

/// `SoundEvent.STREAM_CODEC`: a registered sound, or one sent in its place.
pub type Sound = Holder<SoundEvent, CustomSound>;

pub(crate) fn sound(r: &mut Reader) -> DecodeResult<Sound> {
    holder(r, |r| {
        Ok(CustomSound {
            location: identifier(r)?,
            fixed_range: r.optional(Reader::f32)?,
        })
    })
}

pub(crate) fn write_sound(buf: &mut Vec<u8>, sound: &Sound) {
    write_holder(buf, sound, |buf, custom| {
        write_identifier(buf, &custom.location);
        write_optional(buf, &custom.fixed_range, |buf, range| {
            write_f32(buf, *range)
        });
    });
}

/// `SoundEvent.CODEC`: a registered sound's name, or the one sent in its
/// place as a record.
pub(crate) fn sound_value(sound: &Sound) -> Value {
    match sound {
        Holder::Reference(entry) => entry_value(entry),
        Holder::Direct(custom) => Record::new()
            .field("sound_id", Value::identifier(&custom.location))
            .optional("range", custom.fixed_range.map(Value::Float))
            .build(),
    }
}

/// `ListTag.tryUnwrap`: a list of mixed types holds each element that is
/// not a compound inside one, under an empty name.
fn unwrapped(element: &NbtTag) -> &NbtTag {
    if let NbtTag::Compound(compound) = element
        && compound.len() == 1
        && let Some(inner) = compound.get("")
    {
        return inner;
    }
    element
}

/// `NbtOps.convertTo`: a tag as the value of the same shape.
pub(crate) fn tag_value(tag: &NbtTag) -> Value {
    match tag {
        NbtTag::Byte(v) => Value::Byte(*v),
        NbtTag::Short(v) => Value::Short(*v),
        NbtTag::Int(v) => Value::Int(*v),
        NbtTag::Long(v) => Value::Long(*v),
        NbtTag::Float(v) => Value::Float(*v),
        NbtTag::Double(v) => Value::Double(*v),
        NbtTag::ByteArray(v) => Value::byte_list(v),
        NbtTag::String(v) => Value::string(&v.to_str()),
        NbtTag::List(list) => Value::list(
            list.as_nbt_tags()
                .iter()
                .map(|tag| tag_value(unwrapped(tag))),
        ),
        NbtTag::Compound(compound) => compound_value(compound, None),
        NbtTag::IntArray(v) => Value::int_list(v.iter().copied()),
        NbtTag::LongArray(v) => Value::long_list(v.iter().copied()),
    }
}

/// A compound as a map, with one more entry when `extra` names it.
pub(crate) fn compound_value(
    compound: &simdnbt::owned::NbtCompound,
    extra: Option<(&str, Value)>,
) -> Value {
    let entries = compound
        .iter()
        .map(|(key, value)| (Value::string(&key.to_str()), tag_value(value)));
    let extra = extra.map(|(key, value)| (Value::string(key), value));
    Value::Map(entries.chain(extra).collect())
}

/// A text component's `CODEC` form from the NBT the same codec wrote. The
/// shapes are the same but for its flags (a style's, an NBT text's
/// `interpret`, a player sprite's `hat`), which NBT holds as bytes.
// TODO: a hover showing an item with components of its own and a click
// showing a dialog sent with it have no form here, their flags being bytes
// too; nor is a flag among a translation's arguments told from a byte.
pub(crate) fn text_value(tag: &NbtTag) -> Option<Value> {
    let compound = match tag {
        NbtTag::Compound(compound) => compound,
        NbtTag::List(list) => return texts_value(&list.as_nbt_tags()),
        other => return Some(tag_value(other)),
    };
    fields_value(compound, |key, value| match (key, value) {
        (
            "bold" | "italic" | "underlined" | "strikethrough" | "obfuscated" | "interpret" | "hat",
            NbtTag::Byte(flag),
        ) => Some(Value::Bool(*flag != 0)),
        ("extra" | "with", NbtTag::List(list)) => texts_value(&list.as_nbt_tags()),
        ("separator", text) => text_value(text),
        ("hover_event", NbtTag::Compound(hover)) if hover.contains("components") => None,
        ("click_event", NbtTag::Compound(click)) if click.compound("dialog").is_some() => None,
        ("hover_event", NbtTag::Compound(hover)) => fields_value(hover, |key, value| match key {
            "value" | "name" => text_value(value),
            _ => Some(tag_value(value)),
        }),
        (_, other) => Some(tag_value(other)),
    })
}

/// A compound as a map, each entry's value by its name.
fn fields_value(
    compound: &simdnbt::owned::NbtCompound,
    value: impl Fn(&str, &NbtTag) -> Option<Value>,
) -> Option<Value> {
    let entries = compound.iter().map(|(key, tag)| {
        let key = key.to_str();
        Some((Value::string(&key), value(&key, tag)?))
    });
    Some(Value::Map(entries.collect::<Option<_>>()?))
}

fn texts_value(texts: &[NbtTag]) -> Option<Value> {
    Value::try_list(texts.iter().map(|text| text_value(unwrapped(text))))
}

/// The tag ids of a compound and of its end.
pub(crate) const COMPOUND_ID: u8 = 10;
pub(crate) const END_ID: u8 = 0;

/// `ByteBufCodecs.COMPOUND_TAG` and `TAG`: NBT kept as its bytes, so it goes
/// back out as it came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nbt {
    bytes: Box<[u8]>,
}

impl Nbt {
    pub fn new(tag: &NbtTag) -> Self {
        let mut bytes = Vec::new();
        tag.write(&mut bytes);
        Self {
            bytes: bytes.into(),
        }
    }

    /// A compound whose entries `write` appends to the bytes after its
    /// header, without copying their tags; `None` when it says it wrote none.
    /// The entries of `compound` but `skip`, written where they are.
    pub(crate) fn compound_without(compound: &NbtCompound, skip: &str) -> Option<Self> {
        let mut scratch = Vec::new();
        Self::from_entries(|bytes| {
            for (key, value) in compound.iter() {
                if key.to_str() != skip {
                    push_entry(bytes, &mut scratch, key, value);
                }
            }
            true
        })
    }

    pub(crate) fn from_entries(write: impl FnOnce(&mut Vec<u8>) -> bool) -> Option<Self> {
        let mut bytes = vec![COMPOUND_ID];
        if !write(&mut bytes) {
            return None;
        }
        bytes.push(END_ID);
        Some(Self {
            bytes: bytes.into(),
        })
    }

    /// The value; `None` when the bytes aren't NBT.
    pub fn tag(&self) -> Option<NbtTag> {
        simdnbt::owned::read_tag(&mut Cursor::new(&self.bytes)).ok()
    }

    /// The value when it is a compound.
    pub fn compound(&self) -> Option<simdnbt::owned::NbtCompound> {
        match self.tag()? {
            NbtTag::Compound(compound) => Some(compound),
            _ => None,
        }
    }

    pub(crate) fn read(r: &mut Reader) -> DecodeResult<Self> {
        let bytes = r.nbt()?.into();
        Ok(Self { bytes })
    }

    pub(crate) fn write(&self, buf: &mut Vec<u8>) {
        buf.extend_from_slice(&self.bytes);
    }
}

/// A text component as `ComponentSerialization.STREAM_CODEC` sends it: one
/// NBT value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    nbt: Nbt,
}

impl Text {
    /// Plain text, which the codec writes as a string tag.
    pub fn literal(text: &str) -> Self {
        Self {
            nbt: Nbt::new(&NbtTag::String(text.into())),
        }
    }

    /// The text; `None` when the NBT isn't a text component.
    pub fn component(&self) -> Option<TextComponent> {
        TextComponent::from_nbt_tag(&self.nbt.tag()?).ok()
    }

    /// The text a stack's saved NBT holds: an NBT component, or before 1.21.5
    /// a string of its JSON; `None` when it isn't one.
    pub(crate) fn from_nbt(tag: &NbtTag, format: ItemNbtFormat) -> Option<Self> {
        match (format, tag) {
            (_, NbtTag::String(text)) => Self::from_string(text, format),
            (ItemNbtFormat::Current, tag) => {
                TextComponent::from_nbt_tag(tag).ok()?;
                Some(Self { nbt: Nbt::new(tag) })
            }
            _ => None,
        }
    }

    /// A text saved as a string: plain text, or before 1.21.5 its JSON.
    pub(crate) fn from_string(text: &Mutf8Str, format: ItemNbtFormat) -> Option<Self> {
        if format == ItemNbtFormat::Current {
            return Some(Self::literal(&text.to_str()));
        }
        let tag = json_to_nbt(&serde_json::from_str(&text.to_str()).ok()?);
        TextComponent::from_nbt_tag(&tag).ok()?;
        Some(Self {
            nbt: Nbt::new(&tag),
        })
    }

    /// A text saved as a compound.
    pub(crate) fn from_compound(compound: &NbtCompound) -> Option<Self> {
        // `pomme_text` reads a `NbtTag`, not a borrowed compound.
        let tag = NbtTag::Compound(compound.clone());
        TextComponent::from_nbt_tag(&tag).ok()?;
        Some(Self {
            nbt: Nbt::new(&tag),
        })
    }

    /// A text that is the translation of `key`.
    pub(crate) fn translatable(key: &str) -> Self {
        let translate =
            NbtCompound::from_values(vec![("translate".into(), NbtTag::String(key.into()))]);
        Self {
            nbt: Nbt::new(&NbtTag::Compound(translate)),
        }
    }

    /// `ComponentSerialization.CODEC`'s form.
    pub(crate) fn value(&self) -> Option<Value> {
        text_value(&self.nbt.tag()?)
    }

    pub(crate) fn read(r: &mut Reader) -> DecodeResult<Self> {
        Nbt::read(r).map(|nbt| Self { nbt })
    }

    pub(crate) fn write(&self, buf: &mut Vec<u8>) {
        self.nbt.write(buf);
    }
}

/// Appends a compound entry: the tag's id, then `key`, then its payload,
/// through `scratch` to take the id off its written form.
pub(crate) fn push_entry(
    bytes: &mut Vec<u8>,
    scratch: &mut Vec<u8>,
    key: &Mutf8Str,
    value: &NbtTag,
) {
    scratch.clear();
    value.write(scratch);
    push_header(bytes, scratch[0], key);
    bytes.extend_from_slice(&scratch[1..]);
}

/// Appends a compound entry's id and name, which its payload follows.
pub(crate) fn push_header(bytes: &mut Vec<u8>, id: u8, name: &Mutf8Str) {
    let name = name.as_bytes();
    bytes.push(id);
    bytes.extend_from_slice(&(name.len() as u16).to_be_bytes());
    bytes.extend_from_slice(name);
}

#[cfg(test)]
mod tests {
    use simdnbt::owned::{NbtCompound, NbtList};

    use super::*;

    #[test]
    fn a_mixed_lists_wrapped_elements_are_what_they_hold() {
        let wrapped = NbtCompound::from_values(vec![("".into(), NbtTag::String("x".into()))]);
        let plain = NbtCompound::from_values(vec![("a".into(), NbtTag::Int(1))]);
        let list = NbtTag::List(NbtList::Compound(vec![wrapped, plain.clone()]));
        assert_eq!(
            tag_value(&list),
            Value::list([Value::string("x"), compound_value(&plain, None)])
        );
    }
}
