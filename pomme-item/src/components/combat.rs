//! What an item does in a hand: mining, blocking and charging attacks.

use pomme_protocol::codec::{DecodeResult, Reader};
use pomme_registry::builtin::{BlockKind, DataComponentKind};
use pomme_registry::data::DamageKind;
use pomme_registry::{HolderSet, Identifier};
use simdnbt::owned::NbtTag;

use super::Component;
use super::codec::{
    Sound, data_entry_value, entries_value, float_range, holder_set, holder_set_value, id_enum,
    nbt_bool, nbt_compounds, nbt_count_or, nbt_data_holder_set, nbt_flag, nbt_float, nbt_float_or,
    nbt_holder_set, nbt_int, nbt_optional, nbt_or, nbt_sound, non_negative, positive, sound,
    sound_value, write_bool, write_f32, write_holder_set, write_list, write_optional, write_sound,
    write_var_i32,
};
use crate::hash::{Names, Record, Value};

/// Vanilla `Tool.Rule`: how fast some blocks mine and whether they drop.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolRule {
    pub blocks: HolderSet<BlockKind, Identifier>,
    pub speed: Option<f32>,
    pub correct_for_drops: Option<bool>,
}

/// Vanilla `Tool`: what an item mines.
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub rules: Vec<ToolRule>,
    pub default_mining_speed: f32,
    pub damage_per_block: i32,
    pub can_destroy_blocks_in_creative: bool,
}

impl Component for Tool {
    const KIND: DataComponentKind = DataComponentKind::Tool;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            rules: r.list(usize::MAX, |r| {
                Ok(ToolRule {
                    blocks: holder_set(r)?,
                    speed: r.optional(Reader::f32)?,
                    correct_for_drops: r.optional(Reader::bool)?,
                })
            })?,
            default_mining_speed: r.f32()?,
            damage_per_block: r.var_i32()?,
            can_destroy_blocks_in_creative: r.bool()?,
        })
    }

    fn from_nbt(tag: &NbtTag, _: &dyn Names) -> Option<Self> {
        let NbtTag::Compound(compound) = tag else {
            return None;
        };
        let rules = nbt_compounds(compound.get("rules")?)?;
        let rules = rules.iter().map(|rule| {
            Some(ToolRule {
                blocks: nbt_holder_set(rule.get("blocks")?)?,
                speed: nbt_optional(rule, "speed", |tag| {
                    nbt_float(tag).filter(|speed| positive(*speed))
                })?,
                correct_for_drops: nbt_optional(rule, "correct_for_drops", nbt_bool)?,
            })
        });
        Some(Self {
            rules: rules.collect::<Option<_>>()?,
            default_mining_speed: nbt_float_or(compound, "default_mining_speed", 1.0, |_| true)?,
            damage_per_block: nbt_count_or(compound, "damage_per_block", 1)?,
            can_destroy_blocks_in_creative: nbt_flag(
                compound,
                "can_destroy_blocks_in_creative",
                true,
            )?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_list(buf, &self.rules, |buf, rule| {
            write_holder_set(buf, &rule.blocks);
            write_optional(buf, &rule.speed, |buf, speed| write_f32(buf, *speed));
            write_optional(buf, &rule.correct_for_drops, |buf, correct| {
                write_bool(buf, *correct);
            });
        });
        write_f32(buf, self.default_mining_speed);
        write_var_i32(buf, self.damage_per_block);
        write_bool(buf, self.can_destroy_blocks_in_creative);
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        let rules = self.rules.iter().map(|rule| {
            Record::new()
                .field("blocks", entries_value(&rule.blocks))
                .optional("speed", rule.speed.map(Value::Float))
                .optional("correct_for_drops", rule.correct_for_drops.map(Value::Bool))
                .build()
        });
        let speed = self.default_mining_speed;
        Some(
            Record::new()
                .field("rules", Value::list(rules))
                .float("default_mining_speed", speed, 1.0)
                .int("damage_per_block", self.damage_per_block, 1)
                .flag(
                    "can_destroy_blocks_in_creative",
                    self.can_destroy_blocks_in_creative,
                    true,
                )
                .build(),
        )
    }
}

/// Vanilla `DataComponents.MINIMUM_ATTACK_CHARGE`: how charged an attack
/// must be to land.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinimumAttackCharge {
    pub value: f32,
}

impl Component for MinimumAttackCharge {
    const KIND: DataComponentKind = DataComponentKind::MinimumAttackCharge;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        let value = r.f32()?;
        Ok(Self { value })
    }

    fn from_nbt(tag: &NbtTag, _: &dyn Names) -> Option<Self> {
        let value = nbt_float(tag).filter(|value| float_range(*value, 0.0, 1.0))?;
        Some(Self { value })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_f32(buf, self.value);
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        Some(Value::Float(self.value))
    }
}

id_enum!(
    /// Vanilla `SwingAnimationType`.
    SwingAnimationType {
        None = 0, "none";
        Whack = 1, "whack";
        Stab = 2, "stab";
    }
);

/// Vanilla `SwingAnimation`: how an arm swings with an item, and for how
/// many ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SwingAnimation {
    pub kind: SwingAnimationType,
    pub duration: i32,
}

impl Default for SwingAnimation {
    fn default() -> Self {
        Self {
            kind: SwingAnimationType::Whack,
            duration: 6,
        }
    }
}

impl SwingAnimation {
    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            kind: SwingAnimationType::read_id(r)?,
            duration: r.var_i32()?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        self.kind.write_id(buf);
        write_var_i32(buf, self.duration);
    }

    fn from_nbt(tag: &NbtTag) -> Option<Self> {
        let NbtTag::Compound(compound) = tag else {
            return None;
        };
        let default = Self::default();
        Some(Self {
            kind: nbt_or(compound, "type", default.kind, |tag| {
                SwingAnimationType::from_name(&tag.string()?.to_str())
            })?,
            duration: nbt_count_or(compound, "duration", default.duration)?,
        })
    }

    fn value(&self) -> Value {
        let default = Self::default();
        Record::new()
            .unless("type", self.kind == default.kind, || self.kind.name_value())
            .int("duration", self.duration, default.duration)
            .build()
    }
}

macro_rules! swing_animation_component {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub struct $name(pub SwingAnimation);

        impl Component for $name {
            const KIND: DataComponentKind = DataComponentKind::$name;

            fn read(r: &mut Reader) -> DecodeResult<Self> {
                SwingAnimation::read(r).map(Self)
            }

            fn write(&self, buf: &mut Vec<u8>) {
                self.0.write(buf);
            }

            fn value(&self, _: &dyn Names) -> Option<Value> {
                Some(self.0.value())
            }

            fn from_nbt(tag: &NbtTag, _: &dyn Names) -> Option<Self> {
                SwingAnimation::from_nbt(tag).map(Self)
            }
        }
    };
}

swing_animation_component!(
    /// The swing an attack or a mined block shows.
    AttackAnimation
);
swing_animation_component!(
    /// The swing a use of the item shows.
    InteractAnimation
);

/// Vanilla `PiercingWeapon`: a stab that hits everything along the look.
#[derive(Clone, Debug, PartialEq)]
pub struct PiercingWeapon {
    pub deals_knockback: bool,
    pub dismounts: bool,
    pub sound: Option<Sound>,
    pub hit_sound: Option<Sound>,
}

impl Component for PiercingWeapon {
    const KIND: DataComponentKind = DataComponentKind::PiercingWeapon;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            deals_knockback: r.bool()?,
            dismounts: r.bool()?,
            sound: r.optional(sound)?,
            hit_sound: r.optional(sound)?,
        })
    }

    fn from_nbt(tag: &NbtTag, _: &dyn Names) -> Option<Self> {
        let NbtTag::Compound(compound) = tag else {
            return None;
        };
        Some(Self {
            deals_knockback: nbt_flag(compound, "deals_knockback", true)?,
            dismounts: nbt_flag(compound, "dismounts", false)?,
            sound: nbt_optional(compound, "sound", nbt_sound)?,
            hit_sound: nbt_optional(compound, "hit_sound", nbt_sound)?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_bool(buf, self.deals_knockback);
        write_bool(buf, self.dismounts);
        write_optional(buf, &self.sound, write_sound);
        write_optional(buf, &self.hit_sound, write_sound);
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        Some(
            Record::new()
                .flag("deals_knockback", self.deals_knockback, true)
                .flag("dismounts", self.dismounts, false)
                .optional("sound", self.sound.as_ref().map(sound_value))
                .optional("hit_sound", self.hit_sound.as_ref().map(sound_value))
                .build(),
        )
    }
}

/// Vanilla `KineticWeapon.Condition`: how long and how fast a charge must
/// be for one of its effects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KineticWeaponCondition {
    pub max_duration_ticks: i32,
    pub min_speed: f32,
    pub min_relative_speed: f32,
}

impl KineticWeaponCondition {
    fn from_nbt(tag: &NbtTag) -> Option<Self> {
        let NbtTag::Compound(compound) = tag else {
            return None;
        };
        Some(Self {
            max_duration_ticks: nbt_int(compound.get("max_duration_ticks")?).filter(|t| *t >= 0)?,
            min_speed: nbt_float_or(compound, "min_speed", 0.0, |_| true)?,
            min_relative_speed: nbt_float_or(compound, "min_relative_speed", 0.0, |_| true)?,
        })
    }

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            max_duration_ticks: r.var_i32()?,
            min_speed: r.f32()?,
            min_relative_speed: r.f32()?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_var_i32(buf, self.max_duration_ticks);
        write_f32(buf, self.min_speed);
        write_f32(buf, self.min_relative_speed);
    }

    fn value(&self) -> Value {
        let (speed, relative) = (self.min_speed, self.min_relative_speed);
        Record::new()
            .field("max_duration_ticks", Value::Int(self.max_duration_ticks))
            .float("min_speed", speed, 0.0)
            .float("min_relative_speed", relative, 0.0)
            .build()
    }
}

/// Vanilla `KineticWeapon`: a weapon that hits by being carried into its
/// target.
#[derive(Clone, Debug, PartialEq)]
pub struct KineticWeapon {
    pub contact_cooldown_ticks: i32,
    pub delay_ticks: i32,
    pub dismount_conditions: Option<KineticWeaponCondition>,
    pub knockback_conditions: Option<KineticWeaponCondition>,
    pub damage_conditions: Option<KineticWeaponCondition>,
    pub forward_movement: f32,
    pub damage_multiplier: f32,
    pub sound: Option<Sound>,
    pub hit_sound: Option<Sound>,
}

impl Component for KineticWeapon {
    const KIND: DataComponentKind = DataComponentKind::KineticWeapon;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            contact_cooldown_ticks: r.var_i32()?,
            delay_ticks: r.var_i32()?,
            dismount_conditions: r.optional(KineticWeaponCondition::read)?,
            knockback_conditions: r.optional(KineticWeaponCondition::read)?,
            damage_conditions: r.optional(KineticWeaponCondition::read)?,
            forward_movement: r.f32()?,
            damage_multiplier: r.f32()?,
            sound: r.optional(sound)?,
            hit_sound: r.optional(sound)?,
        })
    }

    fn from_nbt(tag: &NbtTag, _: &dyn Names) -> Option<Self> {
        let NbtTag::Compound(compound) = tag else {
            return None;
        };
        let condition = |key| nbt_optional(compound, key, KineticWeaponCondition::from_nbt);
        Some(Self {
            contact_cooldown_ticks: nbt_count_or(compound, "contact_cooldown_ticks", 10)?,
            delay_ticks: nbt_count_or(compound, "delay_ticks", 0)?,
            dismount_conditions: condition("dismount_conditions")?,
            knockback_conditions: condition("knockback_conditions")?,
            damage_conditions: condition("damage_conditions")?,
            forward_movement: nbt_float_or(compound, "forward_movement", 0.0, |_| true)?,
            damage_multiplier: nbt_float_or(compound, "damage_multiplier", 1.0, |_| true)?,
            sound: nbt_optional(compound, "sound", nbt_sound)?,
            hit_sound: nbt_optional(compound, "hit_sound", nbt_sound)?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_var_i32(buf, self.contact_cooldown_ticks);
        write_var_i32(buf, self.delay_ticks);
        for condition in [
            &self.dismount_conditions,
            &self.knockback_conditions,
            &self.damage_conditions,
        ] {
            write_optional(buf, condition, |buf, condition| condition.write(buf));
        }
        write_f32(buf, self.forward_movement);
        write_f32(buf, self.damage_multiplier);
        write_optional(buf, &self.sound, write_sound);
        write_optional(buf, &self.hit_sound, write_sound);
    }

    fn value(&self, _: &dyn Names) -> Option<Value> {
        let condition = |condition: &Option<KineticWeaponCondition>| condition.map(|c| c.value());
        let (forward, multiplier) = (self.forward_movement, self.damage_multiplier);
        Some(
            Record::new()
                .int("contact_cooldown_ticks", self.contact_cooldown_ticks, 10)
                .int("delay_ticks", self.delay_ticks, 0)
                .optional("dismount_conditions", condition(&self.dismount_conditions))
                .optional(
                    "knockback_conditions",
                    condition(&self.knockback_conditions),
                )
                .optional("damage_conditions", condition(&self.damage_conditions))
                .float("forward_movement", forward, 0.0)
                .float("damage_multiplier", multiplier, 1.0)
                .optional("sound", self.sound.as_ref().map(sound_value))
                .optional("hit_sound", self.hit_sound.as_ref().map(sound_value))
                .build(),
        )
    }
}

/// Vanilla `BlocksAttacks.DamageReduction`: how much of some damage a block
/// takes off.
#[derive(Clone, Debug, PartialEq)]
pub struct DamageReduction {
    pub horizontal_blocking_angle: f32,
    pub kind: Option<HolderSet<DamageKind, Identifier>>,
    pub base: f32,
    pub factor: f32,
}

/// Vanilla `BlocksAttacks.ItemDamageFunction`: the durability blocking
/// costs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemDamageFunction {
    pub threshold: f32,
    pub base: f32,
    pub factor: f32,
}

/// Vanilla `BlocksAttacks`: an item that blocks, like a shield.
#[derive(Clone, Debug, PartialEq)]
pub struct BlocksAttacks {
    pub block_delay_seconds: f32,
    pub disable_cooldown_scale: f32,
    pub damage_reductions: Vec<DamageReduction>,
    pub item_damage: ItemDamageFunction,
    pub bypassed_by: Option<HolderSet<DamageKind, Identifier>>,
    pub block_sound: Option<Sound>,
    pub disabled_sound: Option<Sound>,
}

impl Component for BlocksAttacks {
    const KIND: DataComponentKind = DataComponentKind::BlocksAttacks;

    fn read(r: &mut Reader) -> DecodeResult<Self> {
        Ok(Self {
            block_delay_seconds: r.f32()?,
            disable_cooldown_scale: r.f32()?,
            damage_reductions: r.list(usize::MAX, |r| {
                Ok(DamageReduction {
                    horizontal_blocking_angle: r.f32()?,
                    kind: r.optional(holder_set)?,
                    base: r.f32()?,
                    factor: r.f32()?,
                })
            })?,
            item_damage: ItemDamageFunction {
                threshold: r.f32()?,
                base: r.f32()?,
                factor: r.f32()?,
            },
            bypassed_by: r.optional(holder_set)?,
            block_sound: r.optional(sound)?,
            disabled_sound: r.optional(sound)?,
        })
    }

    fn from_nbt(tag: &NbtTag, names: &dyn Names) -> Option<Self> {
        let NbtTag::Compound(compound) = tag else {
            return None;
        };
        let damage_kinds = |tag: &NbtTag| nbt_data_holder_set(tag, names);
        let damage_reductions = match compound.get("damage_reductions") {
            Some(tag) => nbt_compounds(tag)?
                .iter()
                .map(|reduction| {
                    Some(DamageReduction {
                        horizontal_blocking_angle: nbt_float_or(
                            reduction,
                            "horizontal_blocking_angle",
                            90.0,
                            positive,
                        )?,
                        kind: nbt_optional(reduction, "type", damage_kinds)?,
                        base: nbt_float(reduction.get("base")?)?,
                        factor: nbt_float(reduction.get("factor")?)?,
                    })
                })
                .collect::<Option<_>>()?,
            None => vec![DamageReduction {
                horizontal_blocking_angle: 90.0,
                kind: None,
                base: 0.0,
                factor: 1.0,
            }],
        };
        let item_damage = match compound.get("item_damage") {
            Some(NbtTag::Compound(damage)) => ItemDamageFunction {
                threshold: nbt_float(damage.get("threshold")?).filter(|t| non_negative(*t))?,
                base: nbt_float(damage.get("base")?)?,
                factor: nbt_float(damage.get("factor")?)?,
            },
            Some(_) => return None,
            None => ItemDamageFunction {
                threshold: 1.0,
                base: 0.0,
                factor: 1.0,
            },
        };
        Some(Self {
            block_delay_seconds: nbt_float_or(compound, "block_delay_seconds", 0.0, non_negative)?,
            disable_cooldown_scale: nbt_float_or(
                compound,
                "disable_cooldown_scale",
                1.0,
                non_negative,
            )?,
            damage_reductions,
            item_damage,
            bypassed_by: nbt_optional(compound, "bypassed_by", damage_kinds)?,
            block_sound: nbt_optional(compound, "block_sound", nbt_sound)?,
            disabled_sound: nbt_optional(compound, "disabled_sound", nbt_sound)?,
        })
    }

    fn write(&self, buf: &mut Vec<u8>) {
        write_f32(buf, self.block_delay_seconds);
        write_f32(buf, self.disable_cooldown_scale);
        write_list(buf, &self.damage_reductions, |buf, reduction| {
            write_f32(buf, reduction.horizontal_blocking_angle);
            write_optional(buf, &reduction.kind, write_holder_set);
            write_f32(buf, reduction.base);
            write_f32(buf, reduction.factor);
        });
        write_f32(buf, self.item_damage.threshold);
        write_f32(buf, self.item_damage.base);
        write_f32(buf, self.item_damage.factor);
        write_optional(buf, &self.bypassed_by, write_holder_set);
        write_optional(buf, &self.block_sound, write_sound);
        write_optional(buf, &self.disabled_sound, write_sound);
    }

    fn value(&self, names: &dyn Names) -> Option<Value> {
        let kinds = |kinds: &Option<HolderSet<DamageKind, Identifier>>| match kinds {
            Some(kinds) => holder_set_value(kinds, |kind| data_entry_value(kind, names)).map(Some),
            None => Some(None),
        };
        // `List.of(new DamageReduction(90.0f, Optional.empty(), 0.0f, 1.0f))`.
        let default_reductions = matches!(
            self.damage_reductions.as_slice(),
            [DamageReduction {
                horizontal_blocking_angle: 90.0,
                kind: None,
                base: 0.0,
                factor: 1.0,
            }]
        );
        let reductions = self
            .damage_reductions
            .iter()
            .map(|reduction| {
                let angle = reduction.horizontal_blocking_angle;
                Some(
                    Record::new()
                        .float("horizontal_blocking_angle", angle, 90.0)
                        .optional("type", kinds(&reduction.kind)?)
                        .field("base", Value::Float(reduction.base))
                        .field("factor", Value::Float(reduction.factor))
                        .build(),
                )
            })
            .collect::<Option<Vec<_>>>()?;
        let damage = self.item_damage;
        // `ItemDamageFunction.DEFAULT`.
        let default_damage = (damage.threshold, damage.base, damage.factor) == (1.0, 0.0, 1.0);
        let (delay, scale) = (self.block_delay_seconds, self.disable_cooldown_scale);
        Some(
            Record::new()
                .float("block_delay_seconds", delay, 0.0)
                .float("disable_cooldown_scale", scale, 1.0)
                .unless("damage_reductions", default_reductions, || {
                    Value::list(reductions)
                })
                .unless("item_damage", default_damage, || {
                    Record::new()
                        .field("threshold", Value::Float(damage.threshold))
                        .field("base", Value::Float(damage.base))
                        .field("factor", Value::Float(damage.factor))
                        .build()
                })
                .optional("bypassed_by", kinds(&self.bypassed_by)?)
                .optional("block_sound", self.block_sound.as_ref().map(sound_value))
                .optional(
                    "disabled_sound",
                    self.disabled_sound.as_ref().map(sound_value),
                )
                .build(),
        )
    }
}
