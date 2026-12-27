//! Vanilla `BeaconBlockEntity`'s client half: the beam and the pyramid under
//! it.

use pomme_item::components::DyeColor;

use crate::position::BlockPos;
use crate::world::block::{BlockStateData, BlockStateTable, BlockTags};
use crate::world::block_entity::dye_texture_rgb;
use crate::world::chunk::{ChunkStore, HeightmapKind};

const BLOCKS_PER_TICK: usize = 10;
const BASE_CHECK_PERIOD: u64 = 80;
pub const MAX_LEVELS: i32 = 4;
const BASE_TAG: &str = "minecraft:beacon_base_blocks";
const OPAQUE_DAMPENING: u8 = 15;

/// `BeaconBeamOwner.Section`: a stretch of beam of one colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BeamSection {
    pub color: [u8; 3],
    pub height: i32,
}

/// The level a beacon ticks in.
pub struct BeaconLevel<'a> {
    pub chunks: &'a ChunkStore,
    pub table: BlockStateTable,
    pub tags: &'a BlockTags,
    pub game_time: u64,
}

impl BeaconLevel<'_> {
    fn block(&self, x: i32, y: i32, z: i32) -> &BlockStateData {
        self.table
            .block_state_data(self.chunks.get_block_state(x, y, z))
    }
}

#[derive(Clone, Debug)]
pub struct BeaconState {
    sections: Vec<BeamSection>,
    checking: Vec<BeamSection>,
    last_check_y: i32,
    levels: i32,
}

impl Default for BeaconState {
    fn default() -> Self {
        Self {
            sections: Vec::new(),
            checking: Vec::new(),
            last_check_y: i32::MIN,
            levels: 0,
        }
    }
}

impl BeaconState {
    /// `getBeamSections`: none until the beacon has a pyramid.
    pub fn beam(&self) -> &[BeamSection] {
        if self.levels == 0 {
            &[]
        } else {
            &self.sections
        }
    }

    /// `BeaconBlockEntity.tick`, less the effects and sounds, which are the
    /// server's.
    pub fn tick(&mut self, pos: BlockPos, level: &BeaconLevel) {
        let start = if self.last_check_y < pos.y {
            self.checking.clear();
            self.last_check_y = pos.y - 1;
            pos.y
        } else {
            self.last_check_y + 1
        };
        // `getHeight` is the y above the highest block.
        let top = level
            .chunks
            .heightmap_y(HeightmapKind::WorldSurface, pos.x, pos.z);
        for y in (start..=top).take(BLOCKS_PER_TICK) {
            let block = level.block(pos.x, y, pos.z);
            if let Some(color) = beam_color(block.id()) {
                let sections = self.checking.len();
                match self.checking.last_mut() {
                    Some(last) if sections > 1 => {
                        if color == last.color {
                            last.height += 1;
                        } else {
                            let color = average(last.color, color);
                            self.checking.push(BeamSection { color, height: 1 });
                        }
                    }
                    _ => self.checking.push(BeamSection { color, height: 1 }),
                }
            } else {
                let blocked =
                    block.light_props().dampening >= OPAQUE_DAMPENING && block.id() != "bedrock";
                match self.checking.last_mut() {
                    Some(last) if !blocked => last.height += 1,
                    _ => {
                        self.checking.clear();
                        self.last_check_y = top;
                        break;
                    }
                }
            }
            self.last_check_y = y;
        }
        if level.game_time.is_multiple_of(BASE_CHECK_PERIOD) && !self.sections.is_empty() {
            self.levels = base_levels(pos, level);
        }
        if self.last_check_y >= top {
            self.last_check_y = level.chunks.min_y() - 1;
            self.sections.clone_from(&self.checking);
        }
    }
}

/// `updateBase`: how many whole layers of pyramid stand under `pos`.
fn base_levels(pos: BlockPos, level: &BeaconLevel) -> i32 {
    (1..=MAX_LEVELS)
        .take_while(|&step| {
            let y = pos.y - step;
            y >= level.chunks.min_y()
                && (pos.x - step..=pos.x + step).all(|x| {
                    (pos.z - step..=pos.z + step)
                        .all(|z| level.tags.contains(BASE_TAG, level.block(x, y, z).id()))
                })
        })
        .count() as i32
}

/// The colour a `BeaconBeamBlock` gives the beam: the beacon's white, or a
/// stained glass's or pane's dye.
fn beam_color(id: &str) -> Option<[u8; 3]> {
    let dye = if id == "beacon" {
        DyeColor::White
    } else {
        let name = id
            .strip_suffix("_stained_glass")
            .or_else(|| id.strip_suffix("_stained_glass_pane"))?;
        DyeColor::from_name(name)?
    };
    let [_, red, green, blue] = dye_texture_rgb(dye).to_be_bytes();
    Some([red, green, blue])
}

/// `ARGB.average`.
fn average(a: [u8; 3], b: [u8; 3]) -> [u8; 3] {
    std::array::from_fn(|i| a[i].midpoint(b[i]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beacons_and_stained_glass_colour_the_beam() {
        assert_eq!(beam_color("beacon"), Some([0xF9, 0xFF, 0xFE]));
        assert_eq!(beam_color("red_stained_glass"), Some([0xB0, 0x2E, 0x26]));
        assert_eq!(
            beam_color("light_blue_stained_glass_pane"),
            Some([0x3A, 0xB3, 0xDA])
        );
        assert_eq!(beam_color("glass"), None);
        assert_eq!(beam_color("tinted_glass"), None);
    }

    #[test]
    fn colours_average_rounding_down() {
        assert_eq!(average([0, 1, 255], [255, 2, 255]), [127, 1, 255]);
    }
}
