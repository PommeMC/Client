//! `ClientboundSetEntityDataPacket`'s value list: each entry is an index, a
//! serializer id and that serializer's value, with no length prefix, so an
//! unknown serializer ends the packet (`SynchedEntityData.DataValue.read`).

use crate::codec::{DecodeResult, MAX_STRING_LENGTH, Reader};
use crate::item::{ItemCodec, ItemStack, PARTICLE, RESOLVABLE_PROFILE, Shape};

/// `ClientboundSetEntityDataPacket.EOF_MARKER`.
const EOF_MARKER: u8 = 0xFF;

/// The entity variants the client resolves to textures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Cat,
    Cow,
    Wolf,
    Chicken,
    ZombieNautilus,
}

/// How a serializer's value is read: decoded for the ones the client uses,
/// otherwise validated and skipped by shape.
#[derive(Debug)]
pub enum Serializer {
    Byte,
    Int,
    Long,
    Float,
    Bool,
    OptionalComponent,
    ItemStack,
    OptionalBlockPos,
    VillagerData,
    Pose,
    Variant(Variant),
    /// `Rotations.STREAM_CODEC`: three floats, degrees.
    Rotations,
    /// `Direction.STREAM_CODEC`: the 3D data value.
    Direction,
    /// `BLOCK_STATE`: a state id.
    BlockState,
    /// `OPTIONAL_BLOCK_STATE`: a state id, 0 (air) for none.
    OptionalBlockState,
    /// `OPTIONAL_UNSIGNED_INT`: 0 for none, else the value + 1.
    OptionalUnsignedInt,
    /// `PaintingVariant.STREAM_CODEC`, a direct-capable holder.
    PaintingVariant,
    /// `COMPONENT`: a text component's NBT.
    Component,
    /// `VECTOR3`: `ByteBufCodecs.VECTOR3F`.
    Vector3,
    /// `QUATERNION`: `ByteBufCodecs.QUATERNIONF`.
    Quaternion,
    Skip(Shape),
}

impl Serializer {
    /// Skips a native value without decoding it. Items and particles return
    /// false because their callers must translate their version-specific
    /// payloads.
    pub fn skip_native_value(&'static self, r: &mut Reader) -> DecodeResult<bool> {
        let shape: &'static Shape = match self {
            Self::Byte | Self::Bool => {
                r.bytes(1)?;
                return Ok(true);
            }
            Self::Long => {
                r.varlong()?;
                return Ok(true);
            }
            Self::Int
            | Self::Pose
            | Self::Variant(_)
            | Self::Direction
            | Self::BlockState
            | Self::OptionalBlockState
            | Self::OptionalUnsignedInt => &Shape::VarInt,
            Self::Rotations => &Shape::Struct(&[Shape::Float, Shape::Float, Shape::Float]),
            Self::PaintingVariant => &PAINTING_VARIANT,
            Self::Float => &Shape::Float,
            Self::OptionalComponent => &Shape::Optional(&TEXT),
            Self::Component => &TEXT,
            Self::Vector3 => &Shape::Struct(&[Shape::Float, Shape::Float, Shape::Float]),
            Self::Quaternion => {
                &Shape::Struct(&[Shape::Float, Shape::Float, Shape::Float, Shape::Float])
            }
            Self::OptionalBlockPos => &Shape::Optional(&Shape::Long),
            Self::VillagerData => &Shape::Struct(&[Shape::VarInt, Shape::VarInt, Shape::VarInt]),
            Self::ItemStack => return Ok(false),
            Self::Skip(Shape::Ref(shape) | Shape::List(_, shape))
                if std::ptr::eq(*shape, &PARTICLE) =>
            {
                return Ok(false);
            }
            Self::Skip(shape) => shape,
        };
        ItemCodec::native().skip(r, shape)?;
        Ok(true)
    }
}

/// One decoded entry's value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Byte(u8),
    Int(i32),
    Long(i64),
    Float(f32),
    Bool(bool),
    /// A text component's NBT bytes.
    OptionalComponent(Option<Box<[u8]>>),
    Component(Box<[u8]>),
    Vector3([f32; 3]),
    /// x, y, z, w.
    Quaternion([f32; 4]),
    Item(Option<ItemStack>),
    OptionalBlockPos(Option<(i32, i32, i32)>),
    VillagerData {
        kind: u32,
        profession: u32,
        level: u32,
    },
    /// `Pose.id`.
    Pose(u32),
    /// A registry id.
    Variant(Variant, u32),
    /// An armor stand pose, in degrees.
    Rotations([f32; 3]),
    /// `Direction.get3DDataValue`.
    Direction(u32),
    /// A state id in the connection's version.
    BlockState(u32),
    OptionalBlockState(Option<u32>),
    OptionalUnsignedInt(Option<u32>),
    PaintingVariant(PaintingVariant),
    /// A value the client doesn't read.
    Other,
}

/// `PaintingVariant.STREAM_CODEC`'s holder.
#[derive(Clone, Debug, PartialEq)]
pub enum PaintingVariant {
    /// An index into the synced `painting_variant` registry.
    Registered(u32),
    /// `PaintingVariant.DIRECT_STREAM_CODEC`; the title and author aren't kept.
    Direct {
        width: i32,
        height: i32,
        asset_id: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct DataValue {
    pub index: u8,
    pub value: Value,
}

use Serializer as S;
use Shape::*;

/// `PaintingVariant.java:30-32`: a direct-capable holder of width, height,
/// asset id, title and author.
static PAINTING_VARIANT: Shape = Holder(&Struct(&[
    VarInt,
    VarInt,
    Utf(MAX_STRING_LENGTH),
    Optional(&TEXT),
    Optional(&TEXT),
]));

/// `ComponentSerialization.TRUSTED_STREAM_CODEC`: NBT.
const TEXT: Shape = Nbt;
/// A `holderRegistry` id.
const REGISTRY_ID: Shape = VarInt;
/// An `idMapper` enum.
const ENUM: Shape = VarInt;

/// The 26.2 serializers by id, in `EntityDataSerializers`' static-block
/// registration order (`EntityDataSerializers.java:166-210`), which differs
/// from the field order; `$extra` are a later version's appended ones.
macro_rules! serializers_26_2 {
    ($($extra:expr),*) => { &[
    S::Byte,
    S::Int,
    S::Long,
    S::Float,
    // STRING_UTF8
    S::Skip(Utf(MAX_STRING_LENGTH)),
    S::Component,
    S::OptionalComponent,
    S::ItemStack,
    S::Bool,
    S::Rotations,
    // BlockPos
    S::Skip(Long),
    S::OptionalBlockPos,
    S::Direction,
    // OPTIONAL_LIVING_ENTITY_REFERENCE: EntityReference.java:34
    S::Skip(Optional(&Uuid)),
    S::BlockState,
    S::OptionalBlockState,
    S::Skip(Ref(&PARTICLE)),
    S::Skip(List(usize::MAX, &PARTICLE)),
    S::VillagerData,
    S::OptionalUnsignedInt,
    S::Pose,
    S::Variant(Variant::Cat),
    // CAT_SOUND_VARIANT
    S::Skip(REGISTRY_ID),
    S::Variant(Variant::Cow),
    // COW_SOUND_VARIANT
    S::Skip(REGISTRY_ID),
    S::Variant(Variant::Wolf),
    // WOLF_SOUND_VARIANT
    S::Skip(REGISTRY_ID),
    // FROG_VARIANT
    S::Skip(REGISTRY_ID),
    // PIG_VARIANT
    S::Skip(REGISTRY_ID),
    // PIG_SOUND_VARIANT
    S::Skip(REGISTRY_ID),
    S::Variant(Variant::Chicken),
    // CHICKEN_SOUND_VARIANT
    S::Skip(REGISTRY_ID),
    S::Variant(Variant::ZombieNautilus),
    // OPTIONAL_GLOBAL_POS: GlobalPos.java:29, a dimension then a BlockPos.
    S::Skip(Optional(&Struct(&[Utf(MAX_STRING_LENGTH), Long]))),
    S::PaintingVariant,
    // SNIFFER_STATE: an idMapper VarInt, read like INT.
    S::Int,
    // ARMADILLO_STATE: an idMapper VarInt, read like INT.
    S::Int,
    // COPPER_GOLEM_STATE and WEATHERING_COPPER_STATE: idMapper VarInts.
    S::Int,
    S::Int,
    S::Vector3,
    S::Quaternion,
    S::Skip(Ref(&RESOLVABLE_PROFILE)),
    // HUMANOID_ARM
    S::Skip(ENUM),
    $($extra),*
] };
}

pub static SERIALIZERS_26_2: &[Serializer] = serializers_26_2!();

/// 26.3 appended `DYE_COLOR` (`DyeColor.STREAM_CODEC`, an `idMapper` VarInt,
/// read like INT).
pub static SERIALIZERS_26_3: &[Serializer] = serializers_26_2!(S::Int);

impl ItemCodec {
    /// `ClientboundSetEntityDataPacket.unpack`: entries up to the end marker.
    pub fn read_entity_data(&self, r: &mut Reader) -> DecodeResult<Vec<DataValue>> {
        let mut values = Vec::new();
        loop {
            let index = r.u8()?;
            if index == EOF_MARKER {
                return Ok(values);
            }
            let serializer = r.varint()?;
            let serializer = self
                .entity_data_serializers()
                .get(serializer as usize)
                .ok_or_else(|| r.error("unknown entity data serializer"))?;
            let value = self.read_data_value(r, serializer)?;
            values.push(DataValue { index, value });
        }
    }

    fn read_data_value(
        &self,
        r: &mut Reader,
        serializer: &'static Serializer,
    ) -> DecodeResult<Value> {
        Ok(match serializer {
            S::Byte => Value::Byte(r.u8()?),
            S::Int => Value::Int(r.var_i32()?),
            S::Long => Value::Long(r.varlong()? as i64),
            S::Float => Value::Float(r.f32()?),
            S::Bool => Value::Bool(r.bool()?),
            S::OptionalComponent => Value::OptionalComponent(r.optional(|r| {
                let start = r.pos();
                self.skip(r, &TEXT)?;
                Ok(r.since(start).into())
            })?),
            S::Component => Value::Component({
                let start = r.pos();
                self.skip(r, &TEXT)?;
                r.since(start).into()
            }),
            S::Vector3 => Value::Vector3([r.f32()?, r.f32()?, r.f32()?]),
            S::Quaternion => Value::Quaternion([r.f32()?, r.f32()?, r.f32()?, r.f32()?]),
            S::ItemStack => Value::Item(self.read_stack(r)?),
            S::OptionalBlockPos => Value::OptionalBlockPos(r.optional(Reader::block_pos)?),
            S::VillagerData => Value::VillagerData {
                kind: r.varint()?,
                profession: r.varint()?,
                level: r.varint()?,
            },
            S::Pose => Value::Pose(r.varint()?),
            S::Variant(variant) => Value::Variant(*variant, r.varint()?),
            S::Rotations => Value::Rotations([r.f32()?, r.f32()?, r.f32()?]),
            S::Direction => Value::Direction(r.varint()?),
            S::BlockState => Value::BlockState(r.varint()?),
            S::OptionalBlockState => {
                Value::OptionalBlockState(Some(r.varint()?).filter(|&id| id != 0))
            }
            S::OptionalUnsignedInt => Value::OptionalUnsignedInt(r.varint()?.checked_sub(1)),
            // `ByteBufCodecs.holder`: 0, then a direct value, else the id + 1.
            S::PaintingVariant => Value::PaintingVariant(match r.varint()? {
                0 => {
                    let width = r.var_i32()?;
                    let height = r.var_i32()?;
                    let asset_id = r.utf(MAX_STRING_LENGTH)?.to_owned();
                    for _ in 0..2 {
                        r.optional(|r| self.skip(r, &TEXT))?;
                    }
                    PaintingVariant::Direct {
                        width,
                        height,
                        asset_id,
                    }
                }
                id => PaintingVariant::Registered(id - 1),
            }),
            S::Skip(shape) => {
                self.skip(r, shape)?;
                Value::Other
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::item::tests::{codec_26_3 as codec, id_26_3 as id};
    use crate::registries::ClientRegistry;
    use crate::wire::write_varint;

    /// Entity data entries built field by field: (index, serializer, value).
    fn frame(entries: &[(u8, u32, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        for (index, serializer, value) in entries {
            out.push(*index);
            write_varint(&mut out, *serializer);
            out.extend_from_slice(value);
        }
        out.push(EOF_MARKER);
        out
    }

    fn read(bytes: &[u8]) -> DecodeResult<Vec<DataValue>> {
        let mut r = Reader::new(bytes);
        let values = codec().read_entity_data(&mut r)?;
        r.ensure_eof()?;
        Ok(values)
    }

    fn values(bytes: &[u8]) -> Vec<Value> {
        read(bytes)
            .expect("valid entity data")
            .into_iter()
            .map(|v| v.value)
            .collect()
    }

    /// The entries of codec fixture `set_entity_data/<case>`, sent for
    /// `entity`.
    fn vanilla(case: &str, entity: i32) -> Vec<DataValue> {
        let payload = crate::vanilla_fixtures::case(&format!("set_entity_data/{case}"));
        let mut r = Reader::new(&payload);
        assert_eq!(r.var_i32().unwrap(), entity);
        let values = codec().read_entity_data(&mut r).expect("valid entity data");
        r.ensure_eof().unwrap();
        values
    }

    /// One entry per serializer, each at the index of its serializer's id,
    /// by vanilla's encoder (`CodecOracle.entityData`): every value the
    /// client reads decodes, and every other one is skipped by its shape.
    #[test]
    fn every_serializer_matches_vanilla_encoder() {
        use crate::vanilla_fixtures::{registry_id, registry_size};

        let last = |registry| registry_size(registry) as u32 - 1;
        let read: Vec<(u8, Value)> = vec![
            (0, Value::Byte(5)),
            (1, Value::Int(300)),
            (2, Value::Long(127)),
            (3, Value::Float(1.5)),
            (5, Value::Component(Box::from([8, 0, 2, b'h', b'i']))),
            (
                6,
                Value::OptionalComponent(Some(Box::from([8, 0, 2, b'h', b'i']))),
            ),
            (
                7,
                Value::Item(Some(ItemStack {
                    item: registry_id("item", "minecraft:stone"),
                    count: 2,
                    patch: Default::default(),
                })),
            ),
            (8, Value::Bool(true)),
            (9, Value::Rotations([1.0, 2.0, 3.0])),
            (11, Value::OptionalBlockPos(Some((-12, 70, 345)))),
            (
                18,
                Value::VillagerData {
                    kind: registry_id("villager_type", "minecraft:swamp"),
                    profession: registry_id("villager_profession", "minecraft:farmer"),
                    level: 3,
                },
            ),
            // `Direction.NORTH`
            (12, Value::Direction(2)),
            // `Blocks.STONE`'s default state
            (14, Value::BlockState(1)),
            (15, Value::OptionalBlockState(None)),
            (19, Value::OptionalUnsignedInt(Some(4))),
            // `Pose.SLEEPING`
            (20, Value::Pose(2)),
            (21, Value::Variant(Variant::Cat, last("cat_variant"))),
            (23, Value::Variant(Variant::Cow, last("cow_variant"))),
            (25, Value::Variant(Variant::Wolf, last("wolf_variant"))),
            (
                30,
                Value::Variant(Variant::Chicken, last("chicken_variant")),
            ),
            (
                32,
                Value::Variant(Variant::ZombieNautilus, last("zombie_nautilus_variant")),
            ),
            (
                34,
                Value::PaintingVariant(PaintingVariant::Registered(last("painting_variant"))),
            ),
            // DIGGING, UNROLLING, DROPPING_ITEM, WEATHERED
            (35, Value::Int(5)),
            (36, Value::Int(3)),
            (37, Value::Int(3)),
            (38, Value::Int(2)),
            (39, Value::Vector3([1.0, 2.0, 3.0])),
            (40, Value::Quaternion([0.0, 0.0, 0.0, 1.0])),
            // DyeColor.RED
            (43, Value::Int(14)),
        ];
        let expected: Vec<DataValue> = (0..SERIALIZERS_26_3.len() as u8)
            .map(|index| DataValue {
                index,
                value: read
                    .iter()
                    .find(|(at, _)| *at == index)
                    .map_or(Value::Other, |(_, value)| value.clone()),
            })
            .collect();
        assert_eq!(vanilla("every_serializer", 42), expected);
    }

    #[test]
    fn table_covers_every_serializer() {
        assert_eq!(SERIALIZERS_26_2.len(), 43);
        assert_eq!(SERIALIZERS_26_3.len(), 44);
    }

    #[test]
    fn decodes_the_values_the_client_reads() {
        let packed = (5i64 << 38) | ((-3i64 & 0x3ff_ffff) << 12) | (-7i64 & 0xfff);
        let pos = [&[1u8][..], &packed.to_be_bytes()].concat();
        let bytes = frame(&[
            (0, 0, &[0x82]),
            (1, 1, &[0xAC, 0x02]),
            (2, 3, &1.5f32.to_be_bytes()),
            (3, 8, &[1]),
            (4, 6, &[1, 8, 0, 2, b'h', b'i']),
            (5, 6, &[0]),
            (6, 20, &[5]),
            (7, 11, &pos),
            (8, 18, &[2, 3, 4]),
            (9, 23, &[7]),
            (10, 7, &[0]),
        ]);
        assert_eq!(
            values(&bytes),
            [
                Value::Byte(0x82),
                Value::Int(300),
                Value::Float(1.5),
                Value::Bool(true),
                Value::OptionalComponent(Some([8, 0, 2, b'h', b'i'].into())),
                Value::OptionalComponent(None),
                Value::Pose(5),
                Value::OptionalBlockPos(Some((5, -7, -3))),
                Value::VillagerData {
                    kind: 2,
                    profession: 3,
                    level: 4,
                },
                Value::Variant(Variant::Cow, 7),
                Value::Item(None),
            ]
        );
    }

    /// A painting's inline variant (`Holder.direct`) at 9, by vanilla's
    /// encoder: the title is read past.
    #[test]
    fn direct_painting_variant_matches_vanilla_encoder() {
        assert_eq!(
            vanilla("painting_direct", 7),
            [DataValue {
                index: 9,
                value: Value::PaintingVariant(PaintingVariant::Direct {
                    width: 2,
                    height: 1,
                    asset_id: "minecraft:kebab".into(),
                }),
            }]
        );
    }

    /// `CopperGolem`'s weathering (16) WEATHERED and state (17) DROPPING_ITEM,
    /// by vanilla's encoder.
    #[test]
    fn copper_golem_states_match_vanilla_encoder() {
        assert_eq!(
            vanilla("copper_golem", 7),
            [
                DataValue {
                    index: 16,
                    value: Value::Int(2),
                },
                DataValue {
                    index: 17,
                    value: Value::Int(3),
                },
            ]
        );
    }

    /// `Sniffer.DATA_STATE` (index 18) set to DIGGING by vanilla's encoder.
    #[test]
    fn sniffer_state_matches_vanilla_encoder() {
        assert_eq!(
            vanilla("sniffer_state", 7),
            [DataValue {
                index: 18,
                value: Value::Int(5),
            }]
        );
    }

    /// `Armadillo.ARMADILLO_STATE` (index 18) set to UNROLLING by vanilla's
    /// encoder.
    #[test]
    fn armadillo_state_matches_vanilla_encoder() {
        assert_eq!(
            vanilla("armadillo_state", 7),
            [DataValue {
                index: 18,
                value: Value::Int(3),
            }]
        );
    }

    #[test]
    fn decodes_an_item_stack() {
        let stone = id(ClientRegistry::Item, "stone");
        let mut value = vec![3];
        write_varint(&mut value, stone);
        value.extend([0, 0]);
        let [Value::Item(Some(stack))] = &values(&frame(&[(8, 7, &value)]))[..] else {
            panic!("expected one stack");
        };
        assert_eq!((stack.item, stack.count), (stone, 3));
    }

    #[test]
    fn skips_values_by_shape() {
        let dust = id(ClientRegistry::ParticleType, "dust");
        let flame = id(ClientRegistry::ParticleType, "flame");
        let block_source = id(ClientRegistry::PositionSourceType, "block");
        let vibration = id(ClientRegistry::ParticleType, "vibration");
        let mut particles = vec![3];
        write_varint(&mut particles, dust);
        particles.extend([0, 0, 0, 1, 0x3F, 0x80, 0, 0]);
        write_varint(&mut particles, flame);
        write_varint(&mut particles, vibration);
        write_varint(&mut particles, block_source);
        particles.extend([0; 8]);
        particles.push(20);
        let painting = [0, 2, 1, 1, b'a', 1, 8, 0, 1, b't', 0];
        let bytes = frame(&[
            // OPTIONAL_BLOCK_STATE and OPTIONAL_UNSIGNED_INT: sentinel 0.
            (0, 15, &[0]),
            (1, 19, &[0]),
            (2, 17, &particles),
            (3, 41, &[0; 8]),
            (4, 1, &[9]),
            (5, 34, &painting),
        ]);
        let decoded = values(&bytes);
        assert_eq!(decoded[0], Value::OptionalBlockState(None));
        assert_eq!(decoded[1], Value::OptionalUnsignedInt(None));
        assert_eq!(decoded[2..4], [const { Value::Other }; 2]);
        assert_eq!(decoded[4], Value::Int(9));
        // The direct painting's title is read past, not kept.
        assert_eq!(
            decoded[5],
            Value::PaintingVariant(PaintingVariant::Direct {
                width: 2,
                height: 1,
                asset_id: "a".into(),
            })
        );
    }

    #[test]
    fn rejects_unknown_serializers_and_truncation() {
        let err = |bytes: &[u8]| read(bytes).map_err(|e| e.what);
        assert_eq!(
            err(&frame(&[(0, SERIALIZERS_26_3.len() as u32, &[])])),
            Err("unknown entity data serializer")
        );
        assert_eq!(err(&[0, 3, 0x3F]), Err("truncated"));
        assert_eq!(err(&[0, 1, 1]), Err("truncated"));
    }
}
