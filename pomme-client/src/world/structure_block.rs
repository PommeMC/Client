//! Vanilla `StructureBlockEntity`: the settings its data carries, and the
//! gizmos `BlockEntityWithBoundingBoxRenderer` draws for it.

use glam::IVec3;
use pomme_registry::Identifier;
use pomme_registry::identifier::valid_chars;
use simdnbt::owned::{NbtCompound, NbtTag};

use crate::position::BlockPos;
use crate::renderer::gizmo::{self, GizmoLine};

/// `StructureBlockEntity.MAX_OFFSET_PER_AXIS`.
pub const MAX_OFFSET_PER_AXIS: i32 = 48;
/// `StructureBlockEntity.MAX_SIZE_PER_AXIS`.
pub const MAX_SIZE_PER_AXIS: i32 = 48;
/// `BlockEntityWithBoundingBoxRenderer.getViewDistance`.
pub const VIEW_DISTANCE: f64 = 96.0;

/// `StructureMode`, in ordinal order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StructureMode {
    Save,
    #[default]
    Load,
    Corner,
    Data,
}

impl StructureMode {
    pub const ALL: [Self; 4] = [Self::Save, Self::Load, Self::Corner, Self::Data];

    /// `getSerializedName`, the block's `mode` property value.
    pub fn name(self) -> &'static str {
        match self {
            Self::Save => "save",
            Self::Load => "load",
            Self::Corner => "corner",
            Self::Data => "data",
        }
    }

    fn from_legacy(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.name().to_ascii_uppercase() == name)
    }
}

/// `Mirror`, in ordinal order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mirror {
    #[default]
    None,
    LeftRight,
    FrontBack,
}

impl Mirror {
    pub const ALL: [Self; 3] = [Self::None, Self::LeftRight, Self::FrontBack];

    fn legacy_name(self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::LeftRight => "LEFT_RIGHT",
            Self::FrontBack => "FRONT_BACK",
        }
    }

    /// `Mirror.symbol`'s translation key.
    pub fn symbol_key(self) -> &'static str {
        match self {
            Self::None => "mirror.none",
            Self::LeftRight => "mirror.left_right",
            Self::FrontBack => "mirror.front_back",
        }
    }
}

/// `Rotation`, in ordinal order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rotation {
    #[default]
    None,
    Clockwise90,
    Clockwise180,
    Counterclockwise90,
}

impl Rotation {
    pub const ALL: [Self; 4] = [
        Self::None,
        Self::Clockwise90,
        Self::Clockwise180,
        Self::Counterclockwise90,
    ];

    /// `getSerializedName`.
    pub fn from_serialized_name(name: &str) -> Option<Self> {
        Some(match name {
            "none" => Self::None,
            "clockwise_90" => Self::Clockwise90,
            "180" => Self::Clockwise180,
            "counterclockwise_90" => Self::Counterclockwise90,
            _ => return None,
        })
    }

    /// `getRotated`.
    pub fn rotated(self, by: Self) -> Self {
        Self::ALL[(self as usize + by as usize) % Self::ALL.len()]
    }

    /// The label of the edit screens' rotation buttons.
    pub fn degrees(self) -> &'static str {
        match self {
            Self::None => "0",
            Self::Clockwise90 => "90",
            Self::Clockwise180 => "180",
            Self::Counterclockwise90 => "270",
        }
    }

    fn legacy_name(self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::Clockwise90 => "CLOCKWISE_90",
            Self::Clockwise180 => "CLOCKWISE_180",
            Self::Counterclockwise90 => "COUNTERCLOCKWISE_90",
        }
    }
}

/// `BoundingBoxRenderable.Mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderMode {
    None,
    Box,
    BoxAndInvisibleBlocks,
}

/// `BlockEntityWithBoundingBoxRenderState.InvisibleBlockType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvisibleBlock {
    Air,
    Barrier,
    Light,
    StructureVoid,
}

impl InvisibleBlock {
    /// The type `BlockEntityWithBoundingBoxRenderer.extract` gives a block.
    pub fn of(block: &str, is_air: bool) -> Option<Self> {
        if is_air {
            return Some(Self::Air);
        }
        match block {
            "structure_void" => Some(Self::StructureVoid),
            "barrier" => Some(Self::Barrier),
            "light" => Some(Self::Light),
            _ => None,
        }
    }

    /// `renderInvisibleBlocks`: air's box is larger than the others'.
    fn scale(self) -> f32 {
        if self == Self::Air { 0.05 } else { 0.0 }
    }

    fn color(self) -> u32 {
        match self {
            Self::Air => gizmo::color_from_float(1.0, 0.5, 0.5, 1.0),
            Self::StructureVoid => gizmo::color_from_float(1.0, 1.0, 0.75, 0.75),
            Self::Barrier => 0xFFFF_0000,
            Self::Light => 0xFFFF_FF00,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructureBlock {
    pub name: String,
    pub author: String,
    pub metadata: String,
    /// Offset of the structure from the block, each axis within
    /// [`MAX_OFFSET_PER_AXIS`].
    pub pos: IVec3,
    pub size: IVec3,
    pub mirror: Mirror,
    pub rotation: Rotation,
    pub mode: StructureMode,
    pub ignore_entities: bool,
    pub strict: bool,
    pub powered: bool,
    pub show_air: bool,
    pub show_bounding_box: bool,
    pub integrity: f32,
    pub seed: i64,
}

impl StructureBlock {
    /// `loadAdditional`.
    pub fn from_nbt(nbt: &NbtCompound) -> Self {
        let string = |key| {
            nbt.string(key)
                .map(|value| value.to_str().into_owned())
                .unwrap_or_default()
        };
        let int = |key, default, min, max| {
            Numeric::of(nbt, key)
                .map_or(default, Numeric::int)
                .clamp(min, max)
        };
        let offset = |key, default| int(key, default, -MAX_OFFSET_PER_AXIS, MAX_OFFSET_PER_AXIS);
        let size = |key| int(key, 0, 0, MAX_SIZE_PER_AXIS);
        let flag = |key, default| Numeric::of(nbt, key).map_or(default, |v| v.byte() != 0);
        let legacy = |key| nbt.string(key).map(|value| value.to_str().into_owned());
        Self {
            name: structure_name(&string("name")),
            author: string("author"),
            metadata: string("metadata"),
            pos: IVec3::new(offset("posX", 0), offset("posY", 1), offset("posZ", 0)),
            size: IVec3::new(size("sizeX"), size("sizeY"), size("sizeZ")),
            rotation: legacy("rotation")
                .and_then(|name| Rotation::ALL.into_iter().find(|r| r.legacy_name() == name))
                .unwrap_or_default(),
            mirror: legacy("mirror")
                .and_then(|name| Mirror::ALL.into_iter().find(|m| m.legacy_name() == name))
                .unwrap_or_default(),
            mode: legacy("mode")
                .and_then(|name| StructureMode::from_legacy(&name))
                .unwrap_or(StructureMode::Data),
            ignore_entities: flag("ignoreEntities", true),
            strict: flag("strict", false),
            powered: flag("powered", false),
            show_air: flag("showair", false),
            show_bounding_box: flag("showboundingbox", true),
            integrity: Numeric::of(nbt, "integrity").map_or(1.0, Numeric::float),
            seed: Numeric::of(nbt, "seed").map_or(0, Numeric::long),
        }
    }

    /// `renderMode`.
    pub fn render_mode(&self) -> RenderMode {
        match self.mode {
            StructureMode::Corner | StructureMode::Data => RenderMode::None,
            StructureMode::Save if self.show_air => RenderMode::BoxAndInvisibleBlocks,
            StructureMode::Load if !self.show_bounding_box => RenderMode::None,
            _ => RenderMode::Box,
        }
    }

    /// `getRenderableBox`: the corner nearest the origin, from the block,
    /// and the size, once mirrored and rotated.
    pub fn renderable_box(&self) -> (IVec3, IVec3) {
        let IVec3 {
            x: x_origin,
            y: y0,
            z: z_origin,
        } = self.pos;
        let y1 = y0 + self.size.y;
        let (x_diff, z_diff) = match self.mirror {
            Mirror::LeftRight => (self.size.x, -self.size.z),
            Mirror::FrontBack => (-self.size.x, self.size.z),
            Mirror::None => (self.size.x, self.size.z),
        };
        let pick = |negative: bool, near: i32| if negative { near } else { near + 1 };
        let (x0, z0, x1, z1) = match self.rotation {
            Rotation::Clockwise90 => {
                let x0 = pick(z_diff < 0, x_origin);
                let z0 = if x_diff < 0 { z_origin + 1 } else { z_origin };
                (x0, z0, x0 - z_diff, z0 + x_diff)
            }
            Rotation::Clockwise180 => {
                let x0 = pick(x_diff < 0, x_origin);
                let z0 = pick(z_diff < 0, z_origin);
                (x0, z0, x0 - x_diff, z0 - z_diff)
            }
            Rotation::Counterclockwise90 => {
                let x0 = if z_diff < 0 { x_origin + 1 } else { x_origin };
                let z0 = pick(x_diff < 0, z_origin);
                (x0, z0, x0 + z_diff, z0 - x_diff)
            }
            Rotation::None => {
                let x0 = if x_diff < 0 { x_origin + 1 } else { x_origin };
                let z0 = if z_diff < 0 { z_origin + 1 } else { z_origin };
                (x0, z0, x0 + x_diff, z0 + z_diff)
            }
        };
        let a = IVec3::new(x0, y0, z0);
        let b = IVec3::new(x1, y1, z1);
        let min = a.min(b);
        (min, a.max(b) - min)
    }

    /// `BlockEntityWithBoundingBoxRenderer.extract` and `submit`, for a
    /// player who can see it: `invisible_at` names the block at a world
    /// position the box shows.
    pub fn gizmos(
        &self,
        block_pos: BlockPos,
        invisible_at: impl Fn(BlockPos) -> Option<InvisibleBlock>,
        out: &mut Vec<GizmoLine>,
    ) {
        let mode = self.render_mode();
        let (local, size) = self.renderable_box();
        if mode == RenderMode::None || size.min_element() < 1 {
            return;
        }
        let origin = IVec3::new(block_pos.x, block_pos.y, block_pos.z) + local;
        push_bounding_box(out, origin, size);
        if mode != RenderMode::BoxAndInvisibleBlocks {
            return;
        }
        for x in 0..size.x {
            for y in 0..size.y {
                for z in 0..size.z {
                    let at = origin + IVec3::new(x, y, z);
                    let Some(block) = invisible_at(BlockPos::new(at.x, at.y, at.z)) else {
                        continue;
                    };
                    let scale = block.scale();
                    let corner = at.as_vec3();
                    let low = (corner + 0.45 - scale).as_dvec3();
                    let high = (corner + 0.55 + scale).as_dvec3();
                    gizmo::cuboid(out, low, high, block.color(), false);
                }
            }
        }
    }
}

/// `BlockEntityWithBoundingBoxRenderer.submit`'s box outline, from its world
/// corner `origin`.
pub fn push_bounding_box(out: &mut Vec<GizmoLine>, origin: IVec3, size: IVec3) {
    if size.min_element() < 1 {
        return;
    }
    gizmo::cuboid(
        out,
        origin.as_dvec3(),
        (origin + size).as_dvec3(),
        gizmo::color_from_float(1.0, 0.9, 0.9, 0.9),
        true,
    );
}

/// A numeric tag, as `TagValueInput.getNumericTag` reads any of them, with
/// each tag type's own conversions.
#[derive(Clone, Copy)]
enum Numeric {
    Integer(i64),
    Float(f32),
    Double(f64),
}

impl Numeric {
    fn of(nbt: &NbtCompound, key: &str) -> Option<Self> {
        Some(match nbt.get(key)? {
            NbtTag::Byte(v) => Self::Integer(i64::from(*v)),
            NbtTag::Short(v) => Self::Integer(i64::from(*v)),
            NbtTag::Int(v) => Self::Integer(i64::from(*v)),
            NbtTag::Long(v) => Self::Integer(*v),
            NbtTag::Float(v) => Self::Float(*v),
            NbtTag::Double(v) => Self::Double(*v),
            _ => return None,
        })
    }

    fn int(self) -> i32 {
        match self {
            Self::Integer(v) => v as i32,
            Self::Float(v) => v.floor() as i32,
            Self::Double(v) => v.floor() as i32,
        }
    }

    fn long(self) -> i64 {
        match self {
            Self::Integer(v) => v,
            Self::Float(v) => v as i64,
            Self::Double(v) => v.floor() as i64,
        }
    }

    fn byte(self) -> i8 {
        self.int() as i8
    }

    fn float(self) -> f32 {
        match self {
            Self::Integer(v) => v as f32,
            Self::Float(v) => v,
            Self::Double(v) => v as f32,
        }
    }
}

/// `setStructureName(String)` then `getStructureName`: a valid
/// identifier written in full, otherwise none.
fn structure_name(name: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    let id = Identifier::new(name);
    if valid_chars(id.namespace(), false) && valid_chars(id.path(), true) {
        format!("{}:{}", id.namespace(), id.path())
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn structure(mode: StructureMode, size: IVec3) -> StructureBlock {
        StructureBlock {
            mode,
            size,
            ..StructureBlock::from_nbt(&NbtCompound::new())
        }
    }

    #[test]
    fn missing_fields_take_the_defaults() {
        let block = StructureBlock::from_nbt(&NbtCompound::new());
        assert_eq!(block.pos, IVec3::new(0, 1, 0));
        assert_eq!(block.size, IVec3::ZERO);
        assert_eq!(block.mode, StructureMode::Data);
        assert!(block.ignore_entities && block.show_bounding_box && !block.show_air);
        assert_eq!(block.integrity, 1.0);
        assert_eq!(block.name, "");
    }

    #[test]
    fn data_is_clamped_and_named_in_full() {
        let mut nbt = NbtCompound::new();
        nbt.insert("posX", 100);
        nbt.insert("sizeY", -3);
        nbt.insert("sizeZ", 7.9f64);
        nbt.insert("mode", "SAVE");
        nbt.insert("rotation", "CLOCKWISE_90");
        nbt.insert("mirror", "bogus");
        nbt.insert("name", "house");
        nbt.insert("showair", 1i8);
        nbt.insert("seed", i64::MAX);
        let block = StructureBlock::from_nbt(&nbt);
        assert_eq!(block.pos.x, MAX_OFFSET_PER_AXIS);
        assert_eq!(block.size, IVec3::new(0, 0, 7));
        assert_eq!(block.mode, StructureMode::Save);
        assert_eq!(block.rotation, Rotation::Clockwise90);
        assert_eq!(block.mirror, Mirror::None);
        assert_eq!(block.name, "minecraft:house");
        assert!(block.show_air);
        assert_eq!(block.seed, i64::MAX);
        assert_eq!(structure_name("Not Valid"), "");
    }

    #[test]
    fn render_mode_follows_the_mode() {
        let mut block = structure(StructureMode::Save, IVec3::ONE);
        assert_eq!(block.render_mode(), RenderMode::Box);
        block.show_bounding_box = false;
        assert_eq!(block.render_mode(), RenderMode::Box);
        block.show_air = true;
        assert_eq!(block.render_mode(), RenderMode::BoxAndInvisibleBlocks);
        block.mode = StructureMode::Load;
        assert_eq!(block.render_mode(), RenderMode::None);
        block.show_bounding_box = true;
        assert_eq!(block.render_mode(), RenderMode::Box);
        block.mode = StructureMode::Corner;
        assert_eq!(block.render_mode(), RenderMode::None);
    }

    #[test]
    fn the_box_turns_with_the_rotation_and_mirror() {
        let mut block = structure(StructureMode::Load, IVec3::new(2, 3, 4));
        assert_eq!(
            block.renderable_box(),
            (IVec3::new(0, 1, 0), IVec3::new(2, 3, 4))
        );
        block.rotation = Rotation::Clockwise90;
        assert_eq!(
            block.renderable_box(),
            (IVec3::new(-3, 1, 0), IVec3::new(4, 3, 2))
        );
        block.rotation = Rotation::None;
        block.mirror = Mirror::LeftRight;
        assert_eq!(
            block.renderable_box(),
            (IVec3::new(0, 1, -3), IVec3::new(2, 3, 4))
        );
    }

    #[test]
    fn show_air_adds_a_box_per_invisible_block() {
        let mut lines = Vec::new();
        let mut block = structure(StructureMode::Save, IVec3::new(2, 1, 1));
        block.gizmos(
            BlockPos::new(10, 0, 0),
            |_| Some(InvisibleBlock::Air),
            &mut lines,
        );
        assert_eq!(lines.len(), 12);
        lines.clear();
        block.show_air = true;
        block.gizmos(
            BlockPos::new(10, 0, 0),
            |pos| (pos.x == 10).then_some(InvisibleBlock::Air),
            &mut lines,
        );
        assert_eq!(lines.len(), 24);
        let air = &lines[12..];
        assert!(
            air.iter()
                .all(|line| line.color == InvisibleBlock::Air.color())
        );
        let low = (glam::Vec3::new(10.0, 1.0, 0.0) + 0.45 - 0.05).as_dvec3();
        assert_eq!(air[0].start, low);
        lines.clear();
        block.size = IVec3::new(2, 0, 1);
        block.gizmos(
            BlockPos::new(10, 0, 0),
            |_| Some(InvisibleBlock::Air),
            &mut lines,
        );
        assert!(lines.is_empty());
    }
}
