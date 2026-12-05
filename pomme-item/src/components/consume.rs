//! What using an item does: eating, drinking, potion effects and the
//! cooldown after.

use pomme_protocol::codec::{DecodeResult, Reader};
use pomme_protocol::wire::write_utf;
use pomme_registry::builtin::{
    ConsumeEffectKind, DataComponentKind, MobEffect, Potion, SoundEvent,
};
use pomme_registry::{Holder, HolderSet, Identifier};
use simdnbt::owned::{NbtCompound, NbtList, NbtTag};

use super::Component;
use super::codec::{
    Sound, entries_value, entry_value, holder_set, id_enum, identifier, nbt_builtin, nbt_flag,
    nbt_float, nbt_holder_set, nbt_identifier, nbt_int, nbt_optional, nbt_sound, registry, sound,
    sound_value, string, write_bool, write_f32, write_holder_set, write_i32, write_identifier,
    write_list, write_optional, write_registry, write_sound, write_var_i32,
};
use crate::ItemNbtContext;
use crate::hash::{Names, Record, Value};

/// Vanilla `FoodProperties`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Food {
    pub nutrition: i32,
    pub saturation: f32,
    pub can_always_eat: bool,
}

impl Component for Food {
    const KIND: DataComponentKind = DataComponentKind::Food;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            nutrition: r.var_i32()?,
            saturation: r.f32()?,
            can_always_eat: r.bool()?,
        })
    }

    fn from_nbt(tag: &NbtTag, _: &ItemNbtContext) -> Option<Self> {
        let NbtTag::Compound(compound) = tag else {
            return None;
        };
        Some(Self {
            nutrition: nbt_int(compound.get("nutrition")?).filter(|n| *n >= 0)?,
            saturation: nbt_float(compound.get("saturation")?)?,
            can_always_eat: nbt_flag(compound, "can_always_eat", false)?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_var_i32(buf, self.nutrition);
        write_f32(buf, self.saturation);
        write_bool(buf, self.can_always_eat);
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        Some(
            Record::new()
                .field("nutrition", Value::Int(self.nutrition))
                .field("saturation", Value::Float(self.saturation))
                .flag("can_always_eat", self.can_always_eat, false)
                .build(),
        )
    }
}

/// Vanilla `UseEffects`: how using an item slows and silences its holder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UseEffects {
    pub can_sprint: bool,
    pub interact_vibrations: bool,
    pub speed_multiplier: f32,
}

impl Default for UseEffects {
    /// `UseEffects.DEFAULT`.
    fn default() -> Self {
        Self {
            can_sprint: false,
            interact_vibrations: true,
            speed_multiplier: 0.2,
        }
    }
}

impl Component for UseEffects {
    const KIND: DataComponentKind = DataComponentKind::UseEffects;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            can_sprint: r.bool()?,
            interact_vibrations: r.bool()?,
            speed_multiplier: r.f32()?,
        })
    }

    fn from_nbt(tag: &NbtTag, _: &ItemNbtContext) -> Option<Self> {
        let NbtTag::Compound(compound) = tag else {
            return None;
        };
        let default = Self::default();
        let speed = match compound.get("speed_multiplier") {
            Some(tag) => nbt_float(tag).filter(|speed| (0.0..=1.0).contains(speed))?,
            None => default.speed_multiplier,
        };
        Some(Self {
            can_sprint: nbt_flag(compound, "can_sprint", default.can_sprint)?,
            interact_vibrations: nbt_flag(
                compound,
                "interact_vibrations",
                default.interact_vibrations,
            )?,
            speed_multiplier: speed,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_bool(buf, self.can_sprint);
        write_bool(buf, self.interact_vibrations);
        write_f32(buf, self.speed_multiplier);
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        let default = Self::default();
        let speed = self.speed_multiplier;
        Some(
            Record::new()
                .flag("can_sprint", self.can_sprint, default.can_sprint)
                .flag(
                    "interact_vibrations",
                    self.interact_vibrations,
                    default.interact_vibrations,
                )
                .float("speed_multiplier", speed, default.speed_multiplier)
                .build(),
        )
    }
}

/// Vanilla `UseCooldown`: how long an item, or its group, can't be used
/// again.
#[derive(Clone, Debug, PartialEq)]
pub struct UseCooldown {
    pub seconds: f32,
    pub cooldown_group: Option<Identifier>,
}

impl Component for UseCooldown {
    const KIND: DataComponentKind = DataComponentKind::UseCooldown;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            seconds: r.f32()?,
            cooldown_group: r.optional(identifier)?,
        })
    }

    fn from_nbt(tag: &NbtTag, _: &ItemNbtContext) -> Option<Self> {
        let NbtTag::Compound(compound) = tag else {
            return None;
        };
        Some(Self {
            seconds: nbt_float(compound.get("seconds")?).filter(|seconds| *seconds > 0.0)?,
            cooldown_group: nbt_optional(compound, "cooldown_group", nbt_identifier)?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_f32(buf, self.seconds);
        write_optional(buf, &self.cooldown_group, write_identifier);
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        let group = self.cooldown_group.as_ref().map(Value::identifier);
        Some(
            Record::new()
                .field("seconds", Value::Float(self.seconds))
                .optional("cooldown_group", group)
                .build(),
        )
    }
}

/// Vanilla `MobEffectInstance.Details`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MobEffectDetails {
    pub amplifier: i32,
    pub duration: i32,
    pub ambient: bool,
    pub show_particles: bool,
    pub show_icon: bool,
    pub hidden_effect: Option<Box<MobEffectDetails>>,
}

impl MobEffectDetails {
    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            amplifier: r.var_i32()?,
            duration: r.var_i32()?,
            ambient: r.bool()?,
            show_particles: r.bool()?,
            show_icon: r.bool()?,
            hidden_effect: r.optional(|r| Self::read(r).map(Box::new))?,
        })
    }

    /// `Details.MAP_CODEC`; the icon shows with the particles unless it says
    /// otherwise.
    fn from_nbt(compound: &NbtCompound) -> Option<Self> {
        let show_particles = nbt_flag(compound, "show_particles", true)?;
        let hidden_effect = match compound.get("hidden_effect") {
            Some(NbtTag::Compound(hidden)) => Some(Box::new(Self::from_nbt(hidden)?)),
            Some(_) => return None,
            None => None,
        };
        Some(Self {
            amplifier: compound
                .get("amplifier")
                .map_or(Some(0), nbt_int)
                .filter(|amplifier| (0..=255).contains(amplifier))?,
            duration: compound.get("duration").map_or(Some(0), nbt_int)?,
            ambient: nbt_flag(compound, "ambient", false)?,
            show_particles,
            show_icon: nbt_flag(compound, "show_icon", show_particles)?,
            hidden_effect,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_var_i32(buf, self.amplifier);
        write_var_i32(buf, self.duration);
        write_bool(buf, self.ambient);
        write_bool(buf, self.show_particles);
        write_bool(buf, self.show_icon);
        write_optional(buf, &self.hidden_effect, |buf, hidden| hidden.write(buf));
    }

    /// `Details.MAP_CODEC`; the amplifier is an unsigned byte, and the icon
    /// flag is always written.
    fn fields(&self) -> Record {
        Record::new()
            .unless("amplifier", self.amplifier == 0, || {
                Value::Byte(self.amplifier as i8)
            })
            .int("duration", self.duration, 0)
            .flag("ambient", self.ambient, false)
            .flag("show_particles", self.show_particles, true)
            .field("show_icon", Value::Bool(self.show_icon))
            .optional(
                "hidden_effect",
                self.hidden_effect
                    .as_ref()
                    .map(|hidden| hidden.fields().build()),
            )
    }
}

/// Vanilla `MobEffectInstance`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MobEffectInstance {
    pub id: MobEffect,
    pub details: MobEffectDetails,
}

impl MobEffectInstance {
    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            id: registry(r)?,
            details: MobEffectDetails::read(r)?,
        })
    }

    fn from_nbt(compound: &NbtCompound) -> Option<Self> {
        Some(Self {
            id: nbt_builtin(&compound.string("id")?.to_str())?,
            details: MobEffectDetails::from_nbt(compound)?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_registry(buf, &self.id);
        self.details.write(buf);
    }

    fn value(&self) -> Value {
        Record::new()
            .field("id", entry_value(&self.id))
            .merge(self.details.fields())
            .build()
    }
}

/// Vanilla `PotionContents`: a potion with any effects, colour and name of
/// its own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PotionContents {
    pub potion: Option<Potion>,
    pub custom_color: Option<i32>,
    pub custom_effects: Vec<MobEffectInstance>,
    pub custom_name: Option<String>,
}

impl Component for PotionContents {
    const KIND: DataComponentKind = DataComponentKind::PotionContents;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            potion: r.optional(registry)?,
            custom_color: r.optional(Reader::i32)?,
            custom_effects: r.list(usize::MAX, MobEffectInstance::read)?,
            custom_name: r.optional(string)?,
        })
    }

    /// `PotionContents.CODEC`: a potion's name, or the whole record.
    fn from_nbt(tag: &NbtTag, _: &ItemNbtContext) -> Option<Self> {
        let potion = |tag: &NbtTag| nbt_builtin(&tag.string()?.to_str());
        let NbtTag::Compound(compound) = tag else {
            return Some(Self {
                potion: Some(potion(tag)?),
                ..Self::default()
            });
        };
        let custom_effects = match compound.get("custom_effects") {
            Some(NbtTag::List(NbtList::Compound(effects))) => effects
                .iter()
                .map(MobEffectInstance::from_nbt)
                .collect::<Option<_>>()?,
            Some(NbtTag::List(NbtList::Empty)) | None => Vec::new(),
            Some(_) => return None,
        };
        Some(Self {
            potion: nbt_optional(compound, "potion", potion)?,
            custom_color: nbt_optional(compound, "custom_color", nbt_int)?,
            custom_effects,
            custom_name: nbt_optional(compound, "custom_name", |tag| {
                Some(tag.string()?.to_string())
            })?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_optional(buf, &self.potion, write_registry);
        write_optional(buf, &self.custom_color, |buf, color| write_i32(buf, *color));
        write_list(buf, &self.custom_effects, |buf, effect| effect.write(buf));
        write_optional(buf, &self.custom_name, |buf, name| write_utf(buf, name));
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        let effects = &self.custom_effects;
        Some(
            Record::new()
                .optional("potion", self.potion.as_ref().map(entry_value))
                .optional("custom_color", self.custom_color.map(Value::Int))
                .unless("custom_effects", effects.is_empty(), || {
                    Value::list(effects.iter().map(MobEffectInstance::value))
                })
                .optional(
                    "custom_name",
                    self.custom_name.as_deref().map(Value::string),
                )
                .build(),
        )
    }
}

id_enum!(
    /// Vanilla `ItemUseAnimation`.
    ItemUseAnimation {
        None = 0, "none";
        Eat = 1, "eat";
        Drink = 2, "drink";
        Block = 3, "block";
        Bow = 4, "bow";
        Trident = 5, "trident";
        Crossbow = 6, "crossbow";
        Spyglass = 7, "spyglass";
        TootHorn = 8, "toot_horn";
        Brush = 9, "brush";
        Bundle = 10, "bundle";
        Spear = 11, "spear";
    }
);

/// Vanilla `ConsumeEffect`: something that happens when an item is used up.
#[derive(Clone, Debug, PartialEq)]
pub enum ConsumeEffect {
    ApplyEffects {
        effects: Vec<MobEffectInstance>,
        probability: f32,
    },
    RemoveEffects {
        effects: HolderSet<MobEffect, Identifier>,
    },
    ClearAllEffects,
    TeleportRandomly {
        diameter: f32,
        directional_particles: bool,
    },
    PlaySound {
        sound: Sound,
    },
}

impl ConsumeEffect {
    pub(super) fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(match registry(r)? {
            ConsumeEffectKind::ApplyEffects => Self::ApplyEffects {
                effects: r.list(usize::MAX, MobEffectInstance::read)?,
                probability: r.f32()?,
            },
            ConsumeEffectKind::RemoveEffects => Self::RemoveEffects {
                effects: holder_set(r)?,
            },
            ConsumeEffectKind::ClearAllEffects => Self::ClearAllEffects,
            ConsumeEffectKind::TeleportRandomly => Self::TeleportRandomly {
                diameter: r.f32()?,
                directional_particles: r.bool()?,
            },
            ConsumeEffectKind::PlaySound => Self::PlaySound { sound: sound(r)? },
        })
    }

    /// `ConsumeEffect.CODEC`: the type's own fields beside its name.
    fn from_nbt(compound: &NbtCompound) -> Option<Self> {
        let kind = nbt_builtin(&compound.string("type")?.to_str())?;
        Some(match kind {
            ConsumeEffectKind::ApplyEffects => {
                let NbtList::Compound(effects) = compound.list("effects")? else {
                    return None;
                };
                Self::ApplyEffects {
                    effects: effects
                        .iter()
                        .map(MobEffectInstance::from_nbt)
                        .collect::<Option<_>>()?,
                    probability: match compound.get("probability") {
                        Some(tag) => nbt_float(tag).filter(|p| (0.0..=1.0).contains(p))?,
                        None => 1.0,
                    },
                }
            }
            ConsumeEffectKind::RemoveEffects => Self::RemoveEffects {
                effects: nbt_holder_set(compound.get("effects")?)?,
            },
            ConsumeEffectKind::ClearAllEffects => Self::ClearAllEffects,
            ConsumeEffectKind::TeleportRandomly => Self::TeleportRandomly {
                diameter: match compound.get("diameter") {
                    Some(tag) => nbt_float(tag).filter(|diameter| *diameter > 0.0)?,
                    None => 16.0,
                },
                directional_particles: nbt_flag(compound, "directional_particles", true)?,
            },
            ConsumeEffectKind::PlaySound => Self::PlaySound {
                sound: nbt_sound(compound.get("sound")?)?,
            },
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        match self {
            Self::ApplyEffects {
                effects,
                probability,
            } => {
                write_registry(buf, &ConsumeEffectKind::ApplyEffects);
                write_list(buf, effects, |buf, effect| effect.write(buf));
                write_f32(buf, *probability);
            }
            Self::RemoveEffects { effects } => {
                write_registry(buf, &ConsumeEffectKind::RemoveEffects);
                write_holder_set(buf, effects);
            }
            Self::ClearAllEffects => write_registry(buf, &ConsumeEffectKind::ClearAllEffects),
            Self::TeleportRandomly {
                diameter,
                directional_particles,
            } => {
                write_registry(buf, &ConsumeEffectKind::TeleportRandomly);
                write_f32(buf, *diameter);
                buf.push(u8::from(*directional_particles));
            }
            Self::PlaySound { sound } => {
                write_registry(buf, &ConsumeEffectKind::PlaySound);
                write_sound(buf, sound);
            }
        }
    }

    /// `ConsumeEffect.CODEC`: the type's own fields beside its name.
    pub(super) fn value(&self) -> Value {
        let (kind, fields) = match self {
            Self::ApplyEffects {
                effects,
                probability,
            } => (
                ConsumeEffectKind::ApplyEffects,
                Record::new()
                    .field(
                        "effects",
                        Value::list(effects.iter().map(MobEffectInstance::value)),
                    )
                    .float("probability", *probability, 1.0),
            ),
            Self::RemoveEffects { effects } => (
                ConsumeEffectKind::RemoveEffects,
                Record::new().field("effects", entries_value(effects)),
            ),
            Self::ClearAllEffects => (ConsumeEffectKind::ClearAllEffects, Record::new()),
            Self::TeleportRandomly {
                diameter,
                directional_particles,
            } => (
                ConsumeEffectKind::TeleportRandomly,
                Record::new().float("diameter", *diameter, 16.0).flag(
                    "directional_particles",
                    *directional_particles,
                    true,
                ),
            ),
            Self::PlaySound { sound } => (
                ConsumeEffectKind::PlaySound,
                Record::new().field("sound", sound_value(sound)),
            ),
        };
        fields.field("type", entry_value(&kind)).build()
    }
}

/// Vanilla `Consumable`: how an item is eaten or drunk and what that does.
#[derive(Clone, Debug, PartialEq)]
pub struct Consumable {
    pub consume_seconds: f32,
    pub animation: ItemUseAnimation,
    pub sound: Sound,
    pub has_consume_particles: bool,
    pub on_consume_effects: Vec<ConsumeEffect>,
}

impl Component for Consumable {
    const KIND: DataComponentKind = DataComponentKind::Consumable;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            consume_seconds: r.f32()?,
            animation: ItemUseAnimation::read_id(r)?,
            sound: sound(r)?,
            has_consume_particles: r.bool()?,
            on_consume_effects: r.list(usize::MAX, ConsumeEffect::read)?,
        })
    }

    fn from_nbt(tag: &NbtTag, _: &ItemNbtContext) -> Option<Self> {
        let NbtTag::Compound(compound) = tag else {
            return None;
        };
        let on_consume_effects = match compound.get("on_consume_effects") {
            Some(NbtTag::List(NbtList::Compound(effects))) => effects
                .iter()
                .map(ConsumeEffect::from_nbt)
                .collect::<Option<_>>()?,
            Some(NbtTag::List(NbtList::Empty)) | None => Vec::new(),
            Some(_) => return None,
        };
        Some(Self {
            consume_seconds: match compound.get("consume_seconds") {
                Some(tag) => nbt_float(tag).filter(|seconds| *seconds >= 0.0)?,
                None => 1.6,
            },
            animation: match compound.get("animation") {
                Some(tag) => ItemUseAnimation::from_name(&tag.string()?.to_str())?,
                None => ItemUseAnimation::Eat,
            },
            sound: match compound.get("sound") {
                Some(tag) => nbt_sound(tag)?,
                None => Holder::Reference(SoundEvent::EntityGenericEat),
            },
            has_consume_particles: nbt_flag(compound, "has_consume_particles", true)?,
            on_consume_effects,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_f32(buf, self.consume_seconds);
        self.animation.write_id(buf);
        write_sound(buf, &self.sound);
        write_bool(buf, self.has_consume_particles);
        write_list(buf, &self.on_consume_effects, |buf, effect| {
            effect.write(buf);
        });
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        let seconds = self.consume_seconds;
        let effects = &self.on_consume_effects;
        // `SoundEvents.GENERIC_EAT`.
        let default_sound = self.sound == Holder::Reference(SoundEvent::EntityGenericEat);
        Some(
            Record::new()
                .float("consume_seconds", seconds, 1.6)
                .unless("animation", self.animation == ItemUseAnimation::Eat, || {
                    self.animation.name_value()
                })
                .unless("sound", default_sound, || sound_value(&self.sound))
                .flag("has_consume_particles", self.has_consume_particles, true)
                .unless("on_consume_effects", effects.is_empty(), || {
                    Value::list(effects.iter().map(ConsumeEffect::value))
                })
                .build(),
        )
    }
}
