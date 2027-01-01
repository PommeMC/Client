//! The maps the server sent (`ClientLevel.mapData`), as the client's
//! `MapItemSavedData` keeps them: kept across respawns, cleared by a
//! login.

use std::collections::HashMap;

use pomme_protocol::map::MapPatch;

use crate::ui::text::TextSpan;

/// `MapRenderer.WIDTH` and `HEIGHT`.
pub const MAP_SIZE: usize = 128;
/// `MapItemSavedData.MAX_SCALE`.
pub const MAX_SCALE: i8 = 4;

/// `MapColor`'s colours by id; ids past the last are `MapColor.NONE`.
const MATERIAL_COLORS: [u32; 62] = [
    0x000000, 0x7FB238, 0xF7E9A3, 0xC7C7C7, 0xFF0000, 0xA0A0FF, 0xA7A7A7, 0x007C00, 0xFFFFFF,
    0xA4A8B8, 0x976D4D, 0x707070, 0x4040FF, 0x8F7748, 0xFFFCF5, 0xD87F33, 0xB24CD8, 0x6699D8,
    0xE5E533, 0x7FCC19, 0xF27FA5, 0x4C4C4C, 0x999999, 0x4C7F99, 0x7F3FB2, 0x334CB2, 0x664C33,
    0x667F33, 0x993333, 0x191919, 0xFAEE4D, 0x5CDBD5, 0x4A80FF, 0x00D93A, 0x815631, 0x700200,
    0xD1B1A1, 0x9F5224, 0x95576C, 0x706C8A, 0xBA8524, 0x677535, 0xA04D4E, 0x392923, 0x876B62,
    0x575C5C, 0x7A4958, 0x4C3E5C, 0x4C3223, 0x4C522A, 0x8E3C2E, 0x251610, 0xBD3031, 0x943F61,
    0x5C191D, 0x167E86, 0x3A8E8C, 0x562C3E, 0x14B485, 0x646464, 0xD8AF93, 0x7FA796,
];

/// `MapColor.Brightness` modifiers by id.
const BRIGHTNESS: [u32; 4] = [180, 220, 255, 135];

/// `MapColor.getColorFromPackedId` as RGBA: `NONE` is transparent.
pub fn packed_color(packed: u8) -> [u8; 4] {
    let id = usize::from(packed >> 2);
    match MATERIAL_COLORS.get(id) {
        Some(&col) if id != 0 => {
            let modifier = BRIGHTNESS[usize::from(packed & 3)];
            let channel = |shift: u32| ((col >> shift & 0xFF) * modifier / 255) as u8;
            [channel(16), channel(8), channel(0), 255]
        }
        _ => [0; 4],
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MapDecoration {
    /// An index into `pomme_protocol::map::DECORATION_TYPES`.
    pub kind: u32,
    pub x: i8,
    pub y: i8,
    /// In sixteenths of a turn.
    pub rot: u8,
    pub name: Option<Vec<TextSpan>>,
}

/// `ClientboundMapItemDataPacket`, its names as text.
#[derive(Clone, Debug, PartialEq)]
pub struct MapUpdate {
    pub map_id: i32,
    pub scale: i8,
    pub locked: bool,
    pub decorations: Option<Vec<MapDecoration>>,
    pub color_patch: Option<MapPatch>,
}

pub struct MapData {
    pub scale: i8,
    pub locked: bool,
    colors: Box<[u8]>,
    pub decorations: Vec<MapDecoration>,
    /// Changes with the colours, so a texture knows to upload them again.
    revision: u64,
}

impl MapData {
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// `MapTextureManager.MapInstance.updateTextureIfNeeded`: the colours as
    /// RGBA, row by row.
    pub fn rgba(&self) -> Vec<u8> {
        self.colors
            .iter()
            .flat_map(|&packed| packed_color(packed))
            .collect()
    }

    /// `MapPatch.applyToMap`; vanilla's `setColor` would throw on a patch
    /// running past the map's edge, here that part is left out.
    fn apply_patch(&mut self, patch: &MapPatch) {
        let (start_x, start_y) = (usize::from(patch.start_x), usize::from(patch.start_y));
        for y in 0..usize::from(patch.height) {
            for x in 0..usize::from(patch.width) {
                let (map_x, map_y) = (start_x + x, start_y + y);
                if map_x < MAP_SIZE && map_y < MAP_SIZE {
                    self.colors[map_x + map_y * MAP_SIZE] =
                        patch.colors[x + y * usize::from(patch.width)];
                }
            }
        }
    }
}

#[derive(Default)]
pub struct MapStore {
    maps: HashMap<i32, MapData>,
    revisions: u64,
}

impl MapStore {
    pub fn get(&self, id: i32) -> Option<&MapData> {
        self.maps.get(&id)
    }

    /// `handleLogin`'s new `ClientLevel`. Revisions keep counting, so a texture
    /// of an old map is never taken for a new one's.
    pub fn clear(&mut self) {
        self.maps.clear();
    }

    /// `ClientPacketListener.handleMapItemData`: a map the client hasn't seen
    /// is made with the packet's scale and lock (`createForClient`), which
    /// later packets leave as they are.
    pub fn apply(&mut self, update: MapUpdate) {
        let created = !self.maps.contains_key(&update.map_id);
        let map = self.maps.entry(update.map_id).or_insert_with(|| MapData {
            scale: update.scale,
            locked: update.locked,
            colors: vec![0; MAP_SIZE * MAP_SIZE].into(),
            decorations: Vec::new(),
            revision: 0,
        });
        if let Some(decorations) = update.decorations {
            map.decorations = decorations;
        }
        if let Some(patch) = &update.color_patch {
            map.apply_patch(patch);
        }
        if created || update.color_patch.is_some() {
            self.revisions += 1;
            map.revision = self.revisions;
        }
    }
}

#[cfg(test)]
pub mod fixtures {
    use pomme_item::ItemStackData;
    use pomme_registry::builtin::{DataComponentKind, ItemKind};

    use super::*;

    pub fn blank_update(map_id: i32, scale: i8, locked: bool) -> MapUpdate {
        MapUpdate {
            map_id,
            scale,
            locked,
            decorations: None,
            color_patch: None,
        }
    }

    /// A filled map with id 3, `post` its `MAP_POST_PROCESSING` value.
    pub fn filled_map(count: i32, post: Option<u8>) -> ItemStackData {
        let mut map = ItemStackData::new(ItemKind::FilledMap, count);
        map.component_patch.set(DataComponentKind::MapId, [3]);
        if let Some(post) = post {
            map.component_patch
                .set(DataComponentKind::MapPostProcessing, [post]);
        }
        map
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::blank_update;
    use super::*;

    fn update(map_id: i32, color_patch: Option<MapPatch>) -> MapUpdate {
        MapUpdate {
            color_patch,
            ..blank_update(map_id, 1, false)
        }
    }

    fn patch(start_x: u8, start_y: u8, width: u8, colors: &[u8]) -> MapPatch {
        MapPatch {
            start_x,
            start_y,
            width,
            height: (colors.len() / usize::from(width)) as u8,
            colors: colors.into(),
        }
    }

    #[test]
    fn packed_colors_scale_by_their_brightness() {
        // `GRASS` (0x7FB238) at each brightness, then `NONE` and an unused id.
        assert_eq!(packed_color(1 << 2 | 2), [0x7F, 0xB2, 0x38, 255]);
        assert_eq!(packed_color(1 << 2), [89, 125, 39, 255]);
        assert_eq!(packed_color(1 << 2 | 1), [109, 153, 48, 255]);
        assert_eq!(packed_color(1 << 2 | 3), [67, 94, 29, 255]);
        assert_eq!(packed_color(3), [0; 4]);
        assert_eq!(packed_color(63 << 2 | 2), [0; 4]);
    }

    #[test]
    fn a_patch_lands_row_by_row_and_stops_at_the_edge() {
        let mut maps = MapStore::default();
        maps.apply(update(4, Some(patch(1, 2, 2, &[5, 6, 7, 8]))));
        maps.apply(update(4, Some(patch(127, 127, 2, &[9, 10]))));
        let map = maps.get(4).expect("the map");
        let color = |x: usize, y: usize| map.colors[x + y * MAP_SIZE];
        assert_eq!(
            [color(1, 2), color(2, 2), color(1, 3), color(2, 3)],
            [5, 6, 7, 8]
        );
        assert_eq!(color(127, 127), 9);
    }

    #[test]
    fn only_the_first_packet_sets_scale_and_lock() {
        let mut maps = MapStore::default();
        maps.apply(update(2, None));
        maps.apply(MapUpdate {
            scale: 3,
            locked: true,
            ..update(2, None)
        });
        let map = maps.get(2).expect("the map");
        assert_eq!((map.scale, map.locked), (1, false));
    }

    #[test]
    fn a_cleared_store_takes_a_known_id_anew() {
        let mut maps = MapStore::default();
        maps.apply(blank_update(0, 4, true));
        let revision = maps.get(0).expect("the map").revision();
        maps.clear();
        assert!(maps.get(0).is_none());
        maps.apply(blank_update(0, 0, false));
        let map = maps.get(0).expect("the map");
        assert_eq!((map.scale, map.locked), (0, false));
        assert_ne!(map.revision(), revision);
    }

    #[test]
    fn the_revision_moves_with_the_colors_only() {
        let mut maps = MapStore::default();
        maps.apply(update(1, None));
        let created = maps.get(1).expect("the map").revision();
        maps.apply(MapUpdate {
            decorations: Some(Vec::new()),
            ..update(1, None)
        });
        assert_eq!(maps.get(1).expect("the map").revision(), created);
        maps.apply(update(1, Some(patch(0, 0, 1, &[4]))));
        assert_ne!(maps.get(1).expect("the map").revision(), created);
    }
}
