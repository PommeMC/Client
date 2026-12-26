//! Fireworks, beehives, player heads and decorated pots.

use pomme_protocol::codec::{DecodeResult, Reader};
use pomme_protocol::item::write_template;
use pomme_protocol::wire::write_utf;
use pomme_registry::builtin::{DataComponentKind, EntityKind};
use pomme_registry::data::{BannerPatternKind, DecoratedPotPattern};
use pomme_registry::{Holder, HolderSet, Identifier};
use simdnbt::Mutf8Str;
use simdnbt::owned::NbtTag;

use super::codec::{
    Nbt, compound_value, data_entry_value, entry_value, holder, holder_set, holder_set_value,
    id_enum, identifier, nbt_builtin, nbt_color_ints, nbt_compounds, nbt_elements, nbt_flag,
    nbt_identifier, nbt_int, nbt_optional, nbt_strings, registry, string, write_bool, write_holder,
    write_holder_set, write_i32, write_identifier, write_list, write_optional, write_registry,
    write_var_i32,
};
use super::{Component, DyeColor, read_template, template_value};
use crate::ItemStack;
use crate::hash::{Names, Record, Value};

id_enum!(
    /// Vanilla `FireworkExplosion.Shape`.
    FireworkExplosionShape {
        SmallBall = 0, "small_ball";
        LargeBall = 1, "large_ball";
        Star = 2, "star";
        Creeper = 3, "creeper";
        Burst = 4, "burst";
    }
);

/// Vanilla `FireworkExplosion`: one burst of a firework.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FireworkExplosion {
    pub shape: FireworkExplosionShape,
    pub colors: Vec<i32>,
    pub fade_colors: Vec<i32>,
    pub has_trail: bool,
    pub has_twinkle: bool,
}

impl Component for FireworkExplosion {
    const KIND: DataComponentKind = DataComponentKind::FireworkExplosion;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            shape: FireworkExplosionShape::read_id(r)?,
            colors: r.list(usize::MAX, Reader::i32)?,
            fade_colors: r.list(usize::MAX, Reader::i32)?,
            has_trail: r.bool()?,
            has_twinkle: r.bool()?,
        })
    }

    fn from_nbt(tag: &NbtTag, _: &dyn Names) -> Option<Self> {
        let NbtTag::Compound(compound) = tag else {
            return None;
        };
        let colors = |key| match compound.get(key) {
            Some(tag) => nbt_color_ints(tag),
            None => Some(Vec::new()),
        };
        Some(Self {
            shape: FireworkExplosionShape::from_name(&compound.string("shape")?.to_str())?,
            colors: colors("colors")?,
            fade_colors: colors("fade_colors")?,
            has_trail: nbt_flag(compound, "has_trail", false)?,
            has_twinkle: nbt_flag(compound, "has_twinkle", false)?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        self.shape.write_id(buf);
        write_list(buf, &self.colors, |buf, color| write_i32(buf, *color));
        write_list(buf, &self.fade_colors, |buf, color| write_i32(buf, *color));
        write_bool(buf, self.has_trail);
        write_bool(buf, self.has_twinkle);
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        let colors = |colors: &[i32]| Value::list(colors.iter().map(|color| Value::Int(*color)));
        Some(
            Record::new()
                .field("shape", self.shape.name_value())
                .unless("colors", self.colors.is_empty(), || colors(&self.colors))
                .unless("fade_colors", self.fade_colors.is_empty(), || {
                    colors(&self.fade_colors)
                })
                .flag("has_trail", self.has_trail, false)
                .flag("has_twinkle", self.has_twinkle, false)
                .build(),
        )
    }
}

/// Vanilla `BeehiveBlockEntity.Occupant`: a bee inside a hive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BeehiveOccupant {
    /// `TypedEntityData`: the entity's type, then its data.
    pub entity: EntityKind,
    pub entity_data: Nbt,
    pub ticks_in_hive: i32,
    pub min_ticks_in_hive: i32,
}

/// Vanilla `Bees`: the bees a hive item holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bees {
    pub occupants: Vec<BeehiveOccupant>,
}

impl Component for Bees {
    const KIND: DataComponentKind = DataComponentKind::Bees;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        let occupants = r.list(usize::MAX, |r| {
            Ok(BeehiveOccupant {
                entity: registry(r)?,
                entity_data: Nbt::read(r)?,
                ticks_in_hive: r.var_i32()?,
                min_ticks_in_hive: r.var_i32()?,
            })
        })?;
        Ok(Self { occupants })
    }

    fn from_nbt(tag: &NbtTag, _: &dyn Names) -> Option<Self> {
        let occupants = nbt_compounds(tag)?;
        let occupants = occupants.iter().map(|occupant| {
            let data = occupant.compound("entity_data")?;
            Some(BeehiveOccupant {
                entity: nbt_builtin(&data.string("id")?.to_str())?,
                entity_data: Nbt::compound_without(data, "id")?,
                ticks_in_hive: nbt_int(occupant.get("ticks_in_hive")?)?,
                min_ticks_in_hive: nbt_int(occupant.get("min_ticks_in_hive")?)?,
            })
        });
        Some(Self {
            occupants: occupants.collect::<Option<_>>()?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_list(buf, &self.occupants, |buf, occupant| {
            write_registry(buf, &occupant.entity);
            occupant.entity_data.write(buf);
            write_var_i32(buf, occupant.ticks_in_hive);
            write_var_i32(buf, occupant.min_ticks_in_hive);
        });
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        let occupants = self.occupants.iter().map(|occupant| {
            // `TypedEntityData.codec`: the type goes into the data as `id`.
            let id = ("id", entry_value(&occupant.entity));
            let data = compound_value(&occupant.entity_data.compound()?, Some(id));
            Some(
                Record::new()
                    .field("entity_data", data)
                    .field("ticks_in_hive", Value::Int(occupant.ticks_in_hive))
                    .field("min_ticks_in_hive", Value::Int(occupant.min_ticks_in_hive))
                    .build(),
            )
        });
        Value::try_list(occupants)
    }
}

/// One of a game profile's properties, like its signed `textures`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileProperty {
    pub name: String,
    pub value: String,
    pub signature: Option<String>,
}

/// `ByteBufCodecs.GAME_PROFILE_PROPERTIES`.
fn properties(r: &mut Reader) -> DecodeResult<Vec<ProfileProperty>> {
    const MAX_PROPERTIES: usize = 16;
    r.list(MAX_PROPERTIES, |r| {
        Ok(ProfileProperty {
            name: r.utf(64)?.to_owned(),
            value: r.utf(32767)?.to_owned(),
            signature: r.optional(|r| r.utf(1024).map(str::to_owned))?,
        })
    })
}

fn write_properties(buf: &mut Vec<u8>, properties: &[ProfileProperty]) {
    write_list(buf, properties, |buf, property| {
        write_utf(buf, &property.name);
        write_utf(buf, &property.value);
        write_optional(buf, &property.signature, |buf, signature| {
            write_utf(buf, signature);
        });
    });
}

/// `ByteBufCodecs.PLAYER_NAME`'s length limit.
const MAX_PLAYER_NAME: usize = 16;

/// Vanilla `ResolvableProfile`'s two forms: a whole game profile, or the
/// parts of one that are known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileContents {
    Full {
        id: u128,
        name: String,
        properties: Vec<ProfileProperty>,
    },
    Partial {
        name: Option<String>,
        id: Option<u128>,
        properties: Vec<ProfileProperty>,
    },
}

impl ProfileContents {
    /// `ExtraCodecs.STORED_GAME_PROFILE` when the name and id are both
    /// there, else the parts that are.
    fn new(name: Option<String>, id: Option<u128>, properties: Vec<ProfileProperty>) -> Self {
        match (name, id) {
            (Some(name), Some(id)) => Self::Full {
                id,
                name,
                properties,
            },
            (name, id) => Self::Partial {
                name,
                id,
                properties,
            },
        }
    }
}

/// `StringUtil.isValidPlayerName`: at most sixteen printable characters.
fn player_name(name: &Mutf8Str) -> Option<String> {
    let name = name.to_str();
    (name.chars().count() <= MAX_PLAYER_NAME && name.chars().all(|c| c > ' ' && c < '\u{7f}'))
        .then(|| name.into_owned())
}

/// `UUIDUtil.CODEC`: four ints, most significant first.
fn nbt_uuid(tag: &NbtTag) -> Option<u128> {
    let ints = nbt_elements(tag)?
        .iter()
        .map(nbt_int)
        .collect::<Option<Vec<_>>>()?;
    (ints.len() == 4).then(|| {
        ints.iter()
            .fold(0, |id, int| id << 32 | u128::from(*int as u32))
    })
}

/// `ExtraCodecs.PROPERTY_MAP`: a list of properties, or a map of each name
/// to its values.
fn nbt_properties(tag: &NbtTag) -> Option<Vec<ProfileProperty>> {
    /// `ExtraCodecs.PROPERTY_MAP`'s most properties.
    const MAX_PROPERTIES: usize = 16;
    // `Codec.sizeLimitedString`, which counts UTF-16 units.
    let text = |tag: &NbtTag, max: usize| {
        let text = tag.string()?.to_string();
        (text.encode_utf16().count() <= max).then_some(text)
    };
    if let NbtTag::Compound(map) = tag {
        if map.len() > MAX_PROPERTIES {
            return None;
        }
        let mut properties = Vec::new();
        for (name, values) in map.iter() {
            for value in nbt_strings(values)? {
                properties.push(ProfileProperty {
                    name: name.to_string(),
                    value,
                    signature: None,
                });
            }
        }
        return Some(properties);
    }
    let properties = nbt_compounds(tag)?;
    if properties.len() > MAX_PROPERTIES {
        return None;
    }
    properties
        .iter()
        .map(|property| {
            Some(ProfileProperty {
                name: text(property.get("name")?, 64)?,
                value: text(property.get("value")?, i16::MAX as usize)?,
                signature: nbt_optional(property, "signature", |tag| text(tag, 1024))?,
            })
        })
        .collect()
}

/// Vanilla `PlayerSkin.Patch`: textures and a model that replace the
/// profile's own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayerSkinPatch {
    pub body: Option<Identifier>,
    pub cape: Option<Identifier>,
    pub elytra: Option<Identifier>,
    /// `PlayerModelType`: whether the model is the slim one.
    pub slim: Option<bool>,
}

/// Vanilla `ResolvableProfile`: whose head a player head shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub contents: ProfileContents,
    pub skin_patch: PlayerSkinPatch,
}

impl Component for Profile {
    const KIND: DataComponentKind = DataComponentKind::Profile;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        // `ByteBufCodecs.either`: true for the left value, the full profile.
        let contents = if r.bool()? {
            ProfileContents::Full {
                id: r.uuid()?,
                name: r.utf(MAX_PLAYER_NAME)?.to_owned(),
                properties: properties(r)?,
            }
        } else {
            ProfileContents::Partial {
                name: r.optional(|r| r.utf(MAX_PLAYER_NAME).map(str::to_owned))?,
                id: r.optional(Reader::uuid)?,
                properties: properties(r)?,
            }
        };
        let skin_patch = PlayerSkinPatch {
            body: r.optional(identifier)?,
            cape: r.optional(identifier)?,
            elytra: r.optional(identifier)?,
            slim: r.optional(Reader::bool)?,
        };
        Ok(Self {
            contents,
            skin_patch,
        })
    }

    /// `ResolvableProfile.CODEC`: a player's name, or the record.
    fn from_nbt(tag: &NbtTag, _: &dyn Names) -> Option<Self> {
        let compound = match tag {
            NbtTag::Compound(compound) => compound,
            tag => {
                let name = player_name(tag.string()?)?;
                return Some(Self {
                    contents: ProfileContents::new(Some(name), None, Vec::new()),
                    skin_patch: PlayerSkinPatch::default(),
                });
            }
        };
        let properties = match compound.get("properties") {
            Some(tag) => nbt_properties(tag)?,
            None => Vec::new(),
        };
        let name = nbt_optional(compound, "name", |tag| player_name(tag.string()?))?;
        let id = nbt_optional(compound, "id", nbt_uuid)?;
        let texture = |key| nbt_optional(compound, key, nbt_identifier);
        let slim = nbt_optional(compound, "model", |tag| match &*tag.string()?.to_str() {
            "slim" => Some(true),
            "wide" => Some(false),
            _ => None,
        })?;
        Some(Self {
            contents: ProfileContents::new(name, id, properties),
            skin_patch: PlayerSkinPatch {
                body: texture("texture")?,
                cape: texture("cape")?,
                elytra: texture("elytra")?,
                slim,
            },
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        let write_uuid = |buf: &mut Vec<u8>, id: &u128| buf.extend_from_slice(&id.to_be_bytes());
        match &self.contents {
            ProfileContents::Full {
                id,
                name,
                properties,
            } => {
                write_bool(buf, true);
                write_uuid(buf, id);
                write_utf(buf, name);
                write_properties(buf, properties);
            }
            ProfileContents::Partial {
                name,
                id,
                properties,
            } => {
                write_bool(buf, false);
                write_optional(buf, name, |buf, name| write_utf(buf, name));
                write_optional(buf, id, write_uuid);
                write_properties(buf, properties);
            }
        }
        let patch = &self.skin_patch;
        for texture in [&patch.body, &patch.cape, &patch.elytra] {
            write_optional(buf, texture, write_identifier);
        }
        write_optional(buf, &patch.slim, |buf, slim| write_bool(buf, *slim));
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        // `UUIDUtil.CODEC`: four ints, most significant first.
        let uuid = |id: &u128| {
            Value::int_list(
                id.to_be_bytes()
                    .as_chunks()
                    .0
                    .iter()
                    .map(|c| i32::from_be_bytes(*c)),
            )
        };
        // `ExtraCodecs.PROPERTY_MAP`, which writes a list.
        let properties = |properties: &[ProfileProperty]| {
            Value::list(properties.iter().map(|property| {
                Record::new()
                    .field("name", Value::string(&property.name))
                    .field("value", Value::string(&property.value))
                    .optional(
                        "signature",
                        property.signature.as_deref().map(Value::string),
                    )
                    .build()
            }))
        };
        let (contents, list) = match &self.contents {
            ProfileContents::Full {
                id,
                name,
                properties,
            } => (
                Record::new()
                    .field("id", uuid(id))
                    .field("name", Value::string(name)),
                properties,
            ),
            ProfileContents::Partial {
                name,
                id,
                properties,
            } => (
                Record::new()
                    .optional("name", name.as_deref().map(Value::string))
                    .optional("id", id.as_ref().map(uuid)),
                properties,
            ),
        };
        let contents = contents.unless("properties", list.is_empty(), || properties(list));
        let patch = &self.skin_patch;
        let texture = |texture: &Option<Identifier>| texture.as_ref().map(Value::identifier);
        let model = patch
            .slim
            .map(|slim| Value::string(if slim { "slim" } else { "wide" }));
        Some(
            contents
                .optional("texture", texture(&patch.body))
                .optional("cape", texture(&patch.cape))
                .optional("elytra", texture(&patch.elytra))
                .optional("model", model)
                .build(),
        )
    }
}

/// Vanilla `PotDecorations`: the item on each side of a decorated pot, a
/// side without one empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PotDecorations {
    /// Back, left, right, front.
    pub sides: [ItemStack; 4],
}

impl Component for PotDecorations {
    const KIND: DataComponentKind = DataComponentKind::PotDecorations;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        let mut sides = [const { ItemStack::Empty }; 4];
        for side in &mut sides {
            *side = r.optional(read_template)?.unwrap_or(ItemStack::Empty);
        }
        Ok(Self { sides })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        for side in &self.sides {
            write_optional(buf, &side.to_wire(), |buf, template| {
                write_template(buf, template);
            });
        }
    }

    fn value(&self, names: &dyn Names) -> Option<Value> {
        let mut record = Record::new();
        for (name, side) in ["back", "left", "right", "front"]
            .into_iter()
            .zip(&self.sides)
        {
            if side.is_present() {
                record = record.field(name, template_value(side, names)?);
            }
        }
        Some(record.build())
    }
}

/// A `BannerPattern` sent in place of a registry entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectBannerPattern {
    pub asset_id: Identifier,
    pub translation_key: String,
}

/// One of `BannerPatternLayers`: a pattern and the dye it is drawn in.
#[derive(Clone, Debug, PartialEq)]
pub struct BannerPatternLayer {
    pub pattern: Holder<BannerPatternKind, DirectBannerPattern>,
    pub color: DyeColor,
}

/// Vanilla `DataComponents.BANNER_PATTERNS`: the layers over a banner's or
/// shield's base colour, bottom first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BannerPatterns {
    pub layers: Vec<BannerPatternLayer>,
}

impl Component for BannerPatterns {
    const KIND: DataComponentKind = DataComponentKind::BannerPatterns;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        let layers = r.list(usize::MAX, |r| {
            let pattern = holder(r, |r| {
                Ok(DirectBannerPattern {
                    asset_id: identifier(r)?,
                    translation_key: string(r)?,
                })
            })?;
            let color = DyeColor::read_id(r)?;
            Ok(BannerPatternLayer { pattern, color })
        })?;
        Ok(Self { layers })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_list(buf, &self.layers, |buf, layer| {
            write_holder(buf, &layer.pattern, |buf, direct| {
                write_identifier(buf, &direct.asset_id);
                write_utf(buf, &direct.translation_key);
            });
            layer.color.write_id(buf);
        });
    }

    fn value(&self, names: &dyn Names) -> Option<Value> {
        Value::try_list(self.layers.iter().map(|layer| {
            let pattern = match &layer.pattern {
                Holder::Reference(entry) => data_entry_value(entry, names)?,
                Holder::Direct(direct) => Record::new()
                    .field("asset_id", Value::identifier(&direct.asset_id))
                    .field("translation_key", Value::string(&direct.translation_key))
                    .build(),
            };
            Some(
                Record::new()
                    .field("pattern", pattern)
                    .field("color", layer.color.name_value())
                    .build(),
            )
        }))
    }
}

/// Vanilla `DataComponents.PROVIDES_BANNER_PATTERNS`: the patterns a pattern
/// item offers in the loom.
#[derive(Clone, Debug)]
pub struct ProvidesBannerPatterns {
    pub patterns: HolderSet<BannerPatternKind, Identifier>,
}

impl Component for ProvidesBannerPatterns {
    const KIND: DataComponentKind = DataComponentKind::ProvidesBannerPatterns;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            patterns: holder_set(r)?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_holder_set(buf, &self.patterns);
    }

    fn value(&self, names: &dyn Names) -> Option<Value> {
        holder_set_value(&self.patterns, |pattern| data_entry_value(pattern, names))
    }
}

/// Vanilla `DataComponents.PROVIDES_POTTERY_PATTERN`: the pattern an item
/// puts on a decorated pot's side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProvidesPotteryPattern {
    pub pattern: DecoratedPotPattern,
}

impl Component for ProvidesPotteryPattern {
    const KIND: DataComponentKind = DataComponentKind::ProvidesPotteryPattern;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            pattern: registry(r)?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_registry(buf, &self.pattern);
    }

    fn value(&self, names: &dyn Names) -> Option<Value> {
        data_entry_value(&self.pattern, names)
    }
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::ItemKind;

    use super::*;
    use crate::ItemStackData;

    fn side(kind: ItemKind) -> ItemStack {
        ItemStack::from(ItemStackData::new(kind, 1))
    }

    /// `component/pot_decorations` as the game wrote it: back, left, right,
    /// front, the left side empty.
    #[test]
    fn pot_decorations_match_vanilla_encoder() {
        let bytes = pomme_protocol::vanilla_fixtures::case("component/pot_decorations");
        let decorations = PotDecorations::from_bytes(&bytes).unwrap();
        assert_eq!(
            decorations.sides,
            [
                side(ItemKind::AnglerPotterySherd),
                ItemStack::Empty,
                side(ItemKind::Brick),
                side(ItemKind::HeartPotterySherd),
            ]
        );
        assert_eq!(*decorations.to_bytes(), bytes[..]);
    }

    /// A sherd's pattern is its default component, by the game's own ids.
    #[test]
    fn a_sherd_provides_its_pattern() {
        use pomme_registry::data::DecoratedPotPatternKey;
        use pomme_registry::{DataRegistry, DataRegistryKey};

        let heart = ItemStackData::new(ItemKind::HeartPotterySherd, 1)
            .component::<ProvidesPotteryPattern>()
            .unwrap();
        let id = heart.pattern.protocol_id() as usize;
        assert_eq!(
            DecoratedPotPatternKey::ALL[id].clone().into_ident(),
            Identifier::new("minecraft:heart")
        );
        assert!(
            ItemStackData::new(ItemKind::Brick, 1)
                .component::<ProvidesPotteryPattern>()
                .is_none()
        );
    }
}
