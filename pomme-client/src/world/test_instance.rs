//! Vanilla `TestInstanceBlockEntity`: what its data and its test carry, and
//! what `TestInstanceRenderer` draws for it.

use glam::IVec3;
use pomme_registry::Identifier;
use simdnbt::owned::{NbtCompound, NbtList};

use crate::chat_component::Component;
use crate::net::registry_holder::RegistryHolder;
use crate::position::BlockPos;
use crate::world::structure_block::Rotation;

const TEST_INSTANCE_REGISTRY: &str = "minecraft:test_instance";
/// `STRUCTURE_OFFSET`.
const STRUCTURE_OFFSET: IVec3 = IVec3::new(0, 1, 1);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Cleared,
    Running,
    Finished,
}

#[derive(Clone, Debug)]
pub struct ErrorMarker {
    pub pos: BlockPos,
    pub text: Component,
}

#[derive(Clone, Debug, Default)]
pub struct TestInstance {
    pub test: Option<Identifier>,
    pub size: IVec3,
    /// The block's own turn, on top of the test's.
    pub rotation: Rotation,
    pub ignore_entities: bool,
    pub status: Status,
    pub error_message: Option<Component>,
    pub errors: Vec<ErrorMarker>,
}

/// What the client reads of the block's test, from the synced registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TestInfo {
    pub rotation: Rotation,
    pub padding: i32,
    pub required: bool,
}

impl Default for TestInfo {
    fn default() -> Self {
        Self {
            rotation: Rotation::None,
            padding: 0,
            required: true,
        }
    }
}

impl TestInstance {
    /// `loadAdditional`.
    pub fn from_nbt(nbt: &NbtCompound) -> Self {
        let errors = nbt
            .list("errors")
            .and_then(|list| match list {
                NbtList::Compound(entries) => {
                    Some(entries.iter().filter_map(error_marker).collect())
                }
                _ => None,
            })
            .unwrap_or_default();
        let data = nbt.compound("data").and_then(Self::data);
        Self {
            errors,
            ..data.unwrap_or_default()
        }
    }

    /// `Data.CODEC`: a missing required field fails the whole record.
    fn data(data: &NbtCompound) -> Option<Self> {
        let test = data
            .string("test")
            .map(|name| Identifier::new(name.to_str().as_ref()));
        let status = match data.string("status")?.to_str().as_ref() {
            "cleared" => Status::Cleared,
            "running" => Status::Running,
            "finished" => Status::Finished,
            _ => return None,
        };
        Some(Self {
            test,
            size: vec3i(data, "size")?,
            rotation: Rotation::from_serialized_name(&data.string("rotation")?.to_str())?,
            ignore_entities: data.byte("ignore_entities")? != 0,
            status,
            error_message: component(data, "error_message"),
            errors: Vec::new(),
        })
    }

    /// `getTestHolder`, with the defaults `getRotation`, `getPadding` and
    /// `getBeamSections` fall back to.
    pub fn info(&self, registries: &RegistryHolder) -> TestInfo {
        let entry = self.test.as_ref().and_then(|test| {
            let registry = registries.get(&TEST_INSTANCE_REGISTRY.into())?;
            registry.map.get(test)
        });
        let Some(entry) = entry else {
            return TestInfo::default();
        };
        TestInfo {
            rotation: entry
                .string("rotation")
                .and_then(|name| Rotation::from_serialized_name(&name.to_str()))
                .unwrap_or_default(),
            padding: entry.int("padding").unwrap_or(0),
            required: entry.byte("required").is_none_or(|required| required != 0),
        }
    }

    /// `getRotation`.
    pub fn total_rotation(&self, info: TestInfo) -> Rotation {
        info.rotation.rotated(self.rotation)
    }

    /// `getRenderableBox`: its corner from the block, and its size.
    pub fn renderable_box(&self, info: TestInfo) -> (IVec3, IVec3) {
        let size = match self.total_rotation(info) {
            Rotation::Clockwise90 | Rotation::Counterclockwise90 => {
                IVec3::new(self.size.z, self.size.y, self.size.x)
            }
            Rotation::None | Rotation::Clockwise180 => self.size,
        };
        (STRUCTURE_OFFSET + info.padding, size)
    }

    /// `getBeamSections`: the colour of its one beam.
    pub fn beam_color(&self, info: TestInfo) -> Option<[u8; 3]> {
        match self.status {
            Status::Cleared => None,
            Status::Running => Some([128, 128, 128]),
            Status::Finished if self.error_message.is_none() => Some([0, 255, 0]),
            Status::Finished if info.required => Some([255, 0, 0]),
            Status::Finished => Some([255, 128, 0]),
        }
    }
}

fn vec3i(nbt: &NbtCompound, key: &str) -> Option<IVec3> {
    match nbt.int_array(key)?[..] {
        [x, y, z] => Some(IVec3::new(x, y, z)),
        _ => None,
    }
}

fn component(nbt: &NbtCompound, key: &str) -> Option<Component> {
    Component::from_nbt_tag(nbt.get(key)?).ok()
}

fn error_marker(nbt: &NbtCompound) -> Option<ErrorMarker> {
    let pos = vec3i(nbt, "pos")?;
    Some(ErrorMarker {
        pos: BlockPos::new(pos.x, pos.y, pos.z),
        text: component(nbt, "text")?,
    })
}

#[cfg(test)]
mod tests {
    use simdnbt::owned::NbtTag;

    use super::*;

    fn data(status: &str, error: bool) -> NbtCompound {
        let mut data = NbtCompound::new();
        data.insert("test", "minecraft:always_pass");
        data.insert("size", NbtTag::IntArray(vec![5, 3, 2]));
        data.insert("rotation", "clockwise_90");
        data.insert("ignore_entities", 1i8);
        data.insert("status", status);
        if error {
            data.insert("error_message", "boom");
        }
        NbtCompound::from_values(vec![("data".into(), NbtTag::Compound(data))])
    }

    #[test]
    fn the_box_turns_with_the_test_and_the_block() {
        let test = TestInstance::from_nbt(&data("cleared", false));
        assert!(test.ignore_entities);
        let mut info = TestInfo {
            padding: 2,
            ..TestInfo::default()
        };
        assert_eq!(
            test.renderable_box(info),
            (IVec3::new(2, 3, 3), IVec3::new(2, 3, 5))
        );
        info.rotation = Rotation::Clockwise90;
        assert_eq!(test.renderable_box(info).1, IVec3::new(5, 3, 2));
    }

    #[test]
    fn the_beam_takes_the_status_colour() {
        let color = |status, error, required| {
            let info = TestInfo {
                required,
                ..TestInfo::default()
            };
            TestInstance::from_nbt(&data(status, error)).beam_color(info)
        };
        assert_eq!(color("cleared", false, true), None);
        assert_eq!(color("running", false, true), Some([128, 128, 128]));
        assert_eq!(color("finished", false, true), Some([0, 255, 0]));
        assert_eq!(color("finished", true, true), Some([255, 0, 0]));
        assert_eq!(color("finished", true, false), Some([255, 128, 0]));
    }

    #[test]
    fn error_markers_are_read_without_the_data() {
        let mut marker = NbtCompound::new();
        marker.insert("pos", NbtTag::IntArray(vec![1, 2, 3]));
        marker.insert("text", "wrong block");
        let mut nbt = NbtCompound::new();
        nbt.insert("errors", NbtList::Compound(vec![marker]));
        let test = TestInstance::from_nbt(&nbt);
        assert_eq!(test.errors[0].pos, BlockPos::new(1, 2, 3));
        assert_eq!(test.size, IVec3::ZERO);
    }
}
