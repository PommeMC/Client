//! `map_item_data` (`ClientboundMapItemDataPacket`): a map's scale, lock,
//! decorations and the colours that changed.

use crate::codec::{DecodeResult, Reader};

#[derive(Clone, Debug, PartialEq)]
pub struct MapItemData {
    pub map_id: i32,
    pub scale: i8,
    pub locked: bool,
    /// Replaces every decoration the map had, when present.
    pub decorations: Option<Vec<MapDecoration>>,
    pub color_patch: Option<MapPatch>,
}

/// `MapDecoration.STREAM_CODEC`.
#[derive(Clone, Debug, PartialEq)]
pub struct MapDecoration {
    /// A `map_decoration_type` registry id, an index into [`DECORATION_TYPES`].
    pub kind: u32,
    pub x: i8,
    pub y: i8,
    /// In sixteenths of a turn, masked to `0..16` as the record does.
    pub rot: u8,
    pub name: Option<Box<[u8]>>,
}

/// `MapItemSavedData.MapPatch`: `colors` holds `width * height` packed
/// colours, row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct MapPatch {
    pub start_x: u8,
    pub start_y: u8,
    pub width: u8,
    pub height: u8,
    pub colors: Box<[u8]>,
}

/// A `MapDecorationType` as `MapDecorationTypes` registers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecorationType {
    pub name: &'static str,
    /// The sprite under `textures/map/decorations/`.
    pub asset: &'static str,
    pub show_on_item_frame: bool,
}

/// `MapDecorationTypes` in registration order, which is registry id order.
/// Every version only appended to it, so older servers send the same ids.
pub const DECORATION_TYPES: [DecorationType; 40] = [
    DecorationType {
        name: "player",
        asset: "player",
        show_on_item_frame: false,
    },
    DecorationType {
        name: "frame",
        asset: "frame",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "red_marker",
        asset: "red_marker",
        show_on_item_frame: false,
    },
    DecorationType {
        name: "blue_marker",
        asset: "blue_marker",
        show_on_item_frame: false,
    },
    DecorationType {
        name: "target_x",
        asset: "target_x",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "target_point",
        asset: "target_point",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "player_off_map",
        asset: "player_off_map",
        show_on_item_frame: false,
    },
    DecorationType {
        name: "player_off_limits",
        asset: "player_off_limits",
        show_on_item_frame: false,
    },
    DecorationType {
        name: "mansion",
        asset: "woodland_mansion",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "monument",
        asset: "ocean_monument",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "banner_white",
        asset: "white_banner",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "banner_orange",
        asset: "orange_banner",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "banner_magenta",
        asset: "magenta_banner",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "banner_light_blue",
        asset: "light_blue_banner",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "banner_yellow",
        asset: "yellow_banner",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "banner_lime",
        asset: "lime_banner",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "banner_pink",
        asset: "pink_banner",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "banner_gray",
        asset: "gray_banner",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "banner_light_gray",
        asset: "light_gray_banner",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "banner_cyan",
        asset: "cyan_banner",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "banner_purple",
        asset: "purple_banner",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "banner_blue",
        asset: "blue_banner",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "banner_brown",
        asset: "brown_banner",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "banner_green",
        asset: "green_banner",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "banner_red",
        asset: "red_banner",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "banner_black",
        asset: "black_banner",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "red_x",
        asset: "red_x",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "village_desert",
        asset: "desert_village",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "village_plains",
        asset: "plains_village",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "village_savanna",
        asset: "savanna_village",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "village_snowy",
        asset: "snowy_village",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "village_taiga",
        asset: "taiga_village",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "jungle_temple",
        asset: "jungle_temple",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "swamp_hut",
        asset: "swamp_hut",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "trial_chambers",
        asset: "trial_chambers",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "abandoned_camp",
        asset: "abandoned_camp",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "ancient_city",
        asset: "ancient_city",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "desert_pyramid",
        asset: "desert_pyramid",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "mineshaft",
        asset: "mineshaft",
        show_on_item_frame: true,
    },
    DecorationType {
        name: "ocean_ruin_warm",
        asset: "warm_ocean_ruins",
        show_on_item_frame: true,
    },
];

pub fn read(name: &str, r: &mut Reader) -> Option<DecodeResult<MapItemData>> {
    (name == "map_item_data").then(|| map_item_data(r))
}

fn map_item_data(r: &mut Reader) -> DecodeResult<MapItemData> {
    Ok(MapItemData {
        map_id: r.var_i32()?,
        scale: r.i8()?,
        locked: r.bool()?,
        decorations: r.optional(|r| r.list(usize::MAX, decoration))?,
        color_patch: color_patch(r)?,
    })
}

fn decoration(r: &mut Reader) -> DecodeResult<MapDecoration> {
    Ok(MapDecoration {
        kind: r.varint()?,
        x: r.i8()?,
        y: r.i8()?,
        rot: r.u8()? & 15,
        name: r.optional(|r| Ok(r.nbt()?.into()))?,
    })
}

/// `MapPatch.read`: a zero width means no patch.
fn color_patch(r: &mut Reader) -> DecodeResult<Option<MapPatch>> {
    let width = r.u8()?;
    if width == 0 {
        return Ok(None);
    }
    let height = r.u8()?;
    let start_x = r.u8()?;
    let start_y = r.u8()?;
    let colors: Box<[u8]> = r.byte_array(usize::MAX)?.into();
    if colors.len() < usize::from(width) * usize::from(height) {
        return Err(r.error("map patch shorter than its area"));
    }
    Ok(Some(MapPatch {
        start_x,
        start_y,
        width,
        height,
        colors,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vanilla's own encoding of the packet (`CodecOracle.maps`).
    #[test]
    fn matches_vanilla_encoder() {
        use crate::vanilla_fixtures::{assert_decoded, nbt_string, registry_id};

        let frame = registry_id("map_decoration_type", "minecraft:frame");
        let target_x = registry_id("map_decoration_type", "minecraft:target_x");
        assert_decoded(
            read,
            [
                (
                    "map_item_data/bare",
                    MapItemData {
                        map_id: 0,
                        scale: 0,
                        locked: false,
                        decorations: None,
                        color_patch: None,
                    },
                ),
                (
                    "map_item_data/patch",
                    MapItemData {
                        map_id: 7,
                        scale: 2,
                        locked: true,
                        decorations: Some(vec![
                            MapDecoration {
                                kind: frame,
                                x: -12,
                                y: 34,
                                rot: 5,
                                name: Some(nbt_string("Home")),
                            },
                            MapDecoration {
                                kind: target_x,
                                x: 0,
                                y: -128,
                                rot: 15,
                                name: None,
                            },
                        ]),
                        color_patch: Some(MapPatch {
                            start_x: 1,
                            start_y: 2,
                            width: 2,
                            height: 1,
                            colors: [0x2d, 0x87].into(),
                        }),
                    },
                ),
            ],
        );
    }

    #[test]
    fn decoration_types_are_in_registry_order() {
        use crate::vanilla_fixtures::{registry_id, registry_size};

        assert_eq!(registry_size("map_decoration_type"), DECORATION_TYPES.len());
        for (id, kind) in DECORATION_TYPES.iter().enumerate() {
            let name = format!("minecraft:{}", kind.name);
            assert_eq!(
                registry_id("map_decoration_type", &name) as usize,
                id,
                "{name}"
            );
        }
    }

    #[test]
    fn a_patch_short_of_its_area_is_rejected() {
        // Map 1, scale 0, unlocked, no decorations, a 2x2 patch of 3 colours.
        let bytes = [1, 0, 0, 0, 2, 2, 0, 0, 3, 1, 2, 3];
        assert!(
            read("map_item_data", &mut Reader::new(&bytes))
                .expect("its packet")
                .is_err()
        );
    }
}
