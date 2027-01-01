//! Vanilla `BeaconBlockEntity`'s client half: the beam and the pyramid under
//! it.

use pomme_item::components::DyeColor;

use crate::position::BlockPos;
use crate::world::block::{BlockStateData, BlockStateTable, BlockTags};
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
    Some(dye.texture_color())
}

/// `ARGB.average`.
fn average(a: [u8; 3], b: [u8; 3]) -> [u8; 3] {
    std::array::from_fn(|i| a[i].midpoint(b[i]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::block_tags_for_test;

    const POS: BlockPos = BlockPos::new(8, 64, 8);
    const WHITE: [u8; 3] = [0xF9, 0xFF, 0xFE];
    const RED: [u8; 3] = [0xB0, 0x2E, 0x26];

    #[test]
    fn beacons_and_stained_glass_colour_the_beam() {
        assert_eq!(beam_color("beacon"), Some(WHITE));
        assert_eq!(beam_color("red_stained_glass"), Some(RED));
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

    fn set(chunks: &ChunkStore, x: i32, y: i32, z: i32, name: &str) {
        let table = BlockStateTable::native();
        let state = table.first_state_of(name).expect("a block");
        chunks.set_block_state(x, y, z, state, table);
    }

    fn beacon_world(levels: i32, column: &[(i32, &str)]) -> ChunkStore {
        let chunks = ChunkStore::with_origin_chunk();
        for step in 1..=levels {
            for x in -step..=step {
                for z in -step..=step {
                    set(&chunks, POS.x + x, POS.y - step, POS.z + z, "iron_block");
                }
            }
        }
        set(&chunks, POS.x, POS.y, POS.z, "beacon");
        for &(above, name) in column {
            set(&chunks, POS.x, POS.y + above, POS.z, name);
        }
        chunks
    }

    fn tick(beacon: &mut BeaconState, chunks: &ChunkStore, game_time: u64) {
        let table = BlockStateTable::native();
        let tags = block_tags_for_test(table, &[("beacon_base_blocks", &["iron_block"])]);
        let level = BeaconLevel {
            chunks,
            table,
            tags: &tags,
            game_time,
        };
        beacon.tick(POS, &level);
    }

    fn beam_after(chunks: &ChunkStore, ticks: u64) -> Vec<BeamSection> {
        let mut beacon = BeaconState::default();
        for game_time in 1..=ticks {
            tick(&mut beacon, chunks, game_time);
        }
        beacon.beam().to_vec()
    }

    #[test]
    fn stained_glass_starts_a_section_and_later_colours_mix_in() {
        let column = [
            (3, "red_stained_glass"),
            (4, "red_stained_glass_pane"),
            (5, "white_stained_glass"),
        ];
        let section = |color, height| BeamSection { color, height };
        assert_eq!(
            beam_after(&beacon_world(1, &column), 80),
            [
                section(WHITE, 3),
                section(RED, 2),
                section(average(RED, WHITE), 2)
            ]
        );
    }

    #[test]
    fn an_opaque_block_stops_the_beam_but_bedrock_and_glass_do_not() {
        let beam = |block| beam_after(&beacon_world(1, &[(2, block)]), 80);
        assert!(beam("stone").is_empty());
        assert!(beam("tinted_glass").is_empty());
        assert!(!beam("bedrock").is_empty());
        assert!(!beam("glass").is_empty());
    }

    #[test]
    fn the_beam_waits_for_the_base_check_and_ends_with_the_pyramid() {
        let chunks = beacon_world(1, &[]);
        let mut beacon = BeaconState::default();
        for game_time in 1..80 {
            tick(&mut beacon, &chunks, game_time);
        }
        assert!(beacon.beam().is_empty());
        tick(&mut beacon, &chunks, 80);
        assert!(!beacon.beam().is_empty());
        set(&chunks, POS.x + 1, POS.y - 1, POS.z, "air");
        tick(&mut beacon, &chunks, 81);
        assert!(!beacon.beam().is_empty());
        tick(&mut beacon, &chunks, 160);
        assert!(beacon.beam().is_empty());
    }

    #[test]
    fn levels_count_whole_layers_up_to_four() {
        for (layers, levels) in [(0, 0), (1, 1), (3, 3), (5, 4)] {
            let chunks = beacon_world(layers, &[]);
            let mut beacon = BeaconState::default();
            tick(&mut beacon, &chunks, 1);
            tick(&mut beacon, &chunks, 80);
            assert_eq!(beacon.levels, levels);
        }
    }
}
