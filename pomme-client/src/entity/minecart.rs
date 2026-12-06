//! `AbstractMinecart`'s client side: the kinds, the state its synched data
//! carries, and the rail geometry `OldMinecartBehavior` draws it on.

use glam::DVec3;
use pomme_block::BlockState;
use pomme_registry::builtin::EntityKind;

use super::minecart_lerp::MinecartLerp;
use crate::world::block::BlockStateTable;
use crate::world::chunk::ChunkStore;

/// `AbstractMinecart.DATA_ID_DISPLAY_OFFSET`'s default.
const DEFAULT_DISPLAY_OFFSET: i32 = 6;
/// `MinecartChest.getDefaultDisplayOffset`.
const CHEST_DISPLAY_OFFSET: i32 = 8;
/// `MinecartHopper.getDefaultDisplayOffset`.
const HOPPER_DISPLAY_OFFSET: i32 = 1;
/// `EntityEvent.TNT_PRIME`, which `MinecartTNT.handleEntityEvent` primes on.
pub const PRIME_FUSE_EVENT: i8 = 70;
/// The id older servers send it as, which the sheep's eating shares.
pub const LEGACY_PRIME_FUSE_EVENT: i8 = 10;
/// `MinecartTNT.primeFuse`'s fuse.
pub const PRIMED_FUSE: i32 = 80;
/// `AbstractMinecart.animateHurt` and `VehicleEntity.hurtServer`.
pub const HURT_TIME: i32 = 10;
/// How far under the cart `getCurrentBlockPosOrRailBelow` looks for a rail.
const NEW_RAIL_DEPTH: f64 = 0.1 + 1.0E-5_f32 as f64;
/// `MinecartFurnace.addFuel`'s fuel per item.
const FUEL_PER_ITEM: i32 = 3600;
/// `MinecartFurnace.addFuel`'s cap.
const MAX_FUEL: i32 = 32000;

/// `AbstractMinecart`'s subclasses.
pub const MINECART_KINDS: [EntityKind; 7] = [
    EntityKind::Minecart,
    EntityKind::ChestMinecart,
    EntityKind::CommandBlockMinecart,
    EntityKind::FurnaceMinecart,
    EntityKind::HopperMinecart,
    EntityKind::SpawnerMinecart,
    EntityKind::TntMinecart,
];

pub fn is_minecart(kind: EntityKind) -> bool {
    MINECART_KINDS.contains(&kind)
}

/// What a minecart's synched data holds on the client.
#[derive(Clone, Debug, PartialEq)]
pub struct MinecartState {
    /// `VehicleEntity.DATA_ID_HURT`.
    pub hurt_time: i32,
    /// `VehicleEntity.DATA_ID_HURTDIR`.
    pub hurt_dir: i32,
    /// `VehicleEntity.DATA_ID_DAMAGE`.
    pub damage: f32,
    /// `AbstractMinecart.DATA_ID_CUSTOM_DISPLAY_BLOCK`.
    pub custom_display: Option<u32>,
    /// `AbstractMinecart.DATA_ID_DISPLAY_OFFSET`.
    pub display_offset: i32,
    /// `MinecartFurnace.DATA_ID_FUEL`.
    pub has_fuel: bool,
    /// `MinecartFurnace.fuel`, which only the server loads: the client's
    /// is what its own clicks added.
    fuel: i32,
    /// Whether the data arrived in the layout before the custom display
    /// block became optional: the block's state id at 11, whether it shows
    /// at 13, and the furnace's fuel after both.
    pub legacy_layout: bool,
    legacy_block: u32,
    legacy_custom: bool,
    /// The server's track steps, when it runs `minecart_improvements`
    /// (`NewMinecartBehavior`).
    pub lerp: Option<MinecartLerp>,
    /// `AbstractMinecart.isOnRails`.
    pub on_rails: bool,
}

impl MinecartState {
    pub fn new(kind: EntityKind) -> Self {
        Self {
            hurt_time: 0,
            hurt_dir: 1,
            damage: 0.0,
            custom_display: None,
            display_offset: default_display_offset(kind),
            has_fuel: false,
            fuel: 0,
            legacy_layout: false,
            legacy_block: 0,
            legacy_custom: false,
            lerp: None,
            on_rails: false,
        }
    }

    /// `MinecartFurnace.addFuel`'s room check.
    pub fn has_room_for_fuel(&self) -> bool {
        self.fuel + FUEL_PER_ITEM <= MAX_FUEL
    }

    /// `MinecartFurnace.addFuel`'s `fuel += 3600`.
    pub fn add_fuel(&mut self) {
        self.fuel += FUEL_PER_ITEM;
    }

    /// `AbstractMinecart.animateHurt`.
    pub fn animate_hurt(&mut self) {
        self.hurt_dir = -self.hurt_dir;
        self.hurt_time = HURT_TIME;
        self.damage += self.damage * 10.0;
    }

    /// `AbstractMinecart.tick`'s countdowns.
    pub fn tick(&mut self) {
        if self.hurt_time > 0 {
            self.hurt_time -= 1;
        }
        if self.damage > 0.0 {
            self.damage -= 1.0;
        }
    }

    /// The custom display block of the layout before it became optional: a
    /// state id and a flag, which show it together.
    pub fn set_legacy_block(&mut self, state: u32) {
        self.legacy_layout = true;
        self.legacy_block = state;
        self.sync_legacy_display();
    }

    pub fn set_legacy_custom(&mut self, custom: bool) {
        self.legacy_layout = true;
        self.legacy_custom = custom;
        self.sync_legacy_display();
    }

    fn sync_legacy_display(&mut self) {
        self.custom_display = self.legacy_custom.then_some(self.legacy_block);
    }

    /// `AbstractMinecart.getDisplayBlockState`: the custom block, else the
    /// kind's `getDefaultDisplayBlockState`; `None` for air.
    pub fn display_state(&self, kind: EntityKind, table: BlockStateTable) -> Option<BlockState> {
        if let Some(id) = self.custom_display {
            return table.try_state(id);
        }
        let (block, props): (&str, &[(&str, &str)]) = match kind {
            EntityKind::ChestMinecart => ("chest", &[("facing", "north"), ("type", "single")]),
            EntityKind::CommandBlockMinecart => ("command_block", &[("conditional", "false")]),
            EntityKind::FurnaceMinecart => {
                let lit = if self.has_fuel { "true" } else { "false" };
                return table.state_with("furnace", &[("facing", "north"), ("lit", lit)]);
            }
            EntityKind::HopperMinecart => ("hopper", &[("enabled", "true")]),
            EntityKind::SpawnerMinecart => ("spawner", &[]),
            EntityKind::TntMinecart => ("tnt", &[("unstable", "false")]),
            _ => return None,
        };
        table.state_with(block, props)
    }
}

/// `getDefaultDisplayOffset`.
pub fn default_display_offset(kind: EntityKind) -> i32 {
    match kind {
        EntityKind::ChestMinecart => CHEST_DISPLAY_OFFSET,
        EntityKind::HopperMinecart => HOPPER_DISPLAY_OFFSET,
        _ => DEFAULT_DISPLAY_OFFSET,
    }
}

/// `RailShape`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailShape {
    NorthSouth,
    EastWest,
    AscendingEast,
    AscendingWest,
    AscendingNorth,
    AscendingSouth,
    SouthEast,
    SouthWest,
    NorthWest,
    NorthEast,
}

impl RailShape {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "north_south" => Self::NorthSouth,
            "east_west" => Self::EastWest,
            "ascending_east" => Self::AscendingEast,
            "ascending_west" => Self::AscendingWest,
            "ascending_north" => Self::AscendingNorth,
            "ascending_south" => Self::AscendingSouth,
            "south_east" => Self::SouthEast,
            "south_west" => Self::SouthWest,
            "north_west" => Self::NorthWest,
            "north_east" => Self::NorthEast,
            _ => return None,
        })
    }

    /// `RailShape.isSlope`.
    pub fn is_slope(self) -> bool {
        matches!(
            self,
            Self::AscendingEast | Self::AscendingWest | Self::AscendingNorth | Self::AscendingSouth
        )
    }

    /// `AbstractMinecart.exits`: the offsets of the cells a rail of this
    /// shape leads to.
    pub fn exits(self) -> ([i32; 3], [i32; 3]) {
        const X_NEG: [i32; 3] = [-1, 0, 0];
        const X_POS: [i32; 3] = [1, 0, 0];
        const Z_NEG: [i32; 3] = [0, 0, -1];
        const Z_POS: [i32; 3] = [0, 0, 1];
        const fn below([x, y, z]: [i32; 3]) -> [i32; 3] {
            [x, y - 1, z]
        }
        match self {
            Self::NorthSouth => (Z_NEG, Z_POS),
            Self::EastWest => (X_NEG, X_POS),
            Self::AscendingEast => (below(X_NEG), X_POS),
            Self::AscendingWest => (X_NEG, below(X_POS)),
            Self::AscendingNorth => (Z_NEG, below(Z_POS)),
            Self::AscendingSouth => (below(Z_NEG), Z_POS),
            Self::SouthEast => (Z_POS, X_POS),
            Self::SouthWest => (Z_POS, X_NEG),
            Self::NorthWest => (Z_NEG, X_NEG),
            Self::NorthEast => (Z_NEG, X_POS),
        }
    }
}

/// `BaseRailBlock.isRail` and the shape the rail at a cell has.
pub fn rail_shape_at(
    chunks: &ChunkStore,
    table: BlockStateTable,
    [x, y, z]: [i32; 3],
) -> Option<RailShape> {
    let data = table.block_state_data(chunks.get_block_state(x, y, z));
    matches!(
        data.id(),
        "rail" | "powered_rail" | "detector_rail" | "activator_rail"
    )
    .then(|| data.properties().get("shape"))
    .flatten()
    .and_then(RailShape::from_name)
}

/// `isRail(level.getBlockState(getCurrentBlockPosOrRailBelow()))` under
/// `NewMinecartBehavior`, which looks a tenth of a block lower.
pub fn is_on_rails(chunks: &ChunkStore, table: BlockStateTable, pos: DVec3) -> bool {
    let (x, z) = (pos.x.floor() as i32, pos.z.floor() as i32);
    let below = (pos.y - NEW_RAIL_DEPTH).floor() as i32;
    [below, pos.y.floor() as i32]
        .into_iter()
        .any(|y| rail_shape_at(chunks, table, [x, y, z]).is_some())
}

/// The rail cell `OldMinecartBehavior.getPos` and `getPosOffs` start from:
/// the one at `pos`, else the one below it.
fn rail_cell(
    chunks: &ChunkStore,
    table: BlockStateTable,
    pos: DVec3,
) -> Option<([i32; 3], RailShape)> {
    let cell = [
        pos.x.floor() as i32,
        pos.y.floor() as i32,
        pos.z.floor() as i32,
    ];
    let below = [cell[0], cell[1] - 1, cell[2]];
    let cell = if rail_shape_at(chunks, table, below).is_some() {
        below
    } else {
        cell
    };
    Some((cell, rail_shape_at(chunks, table, cell)?))
}

/// `OldMinecartBehavior.getPos`: where `pos` lies on its rail.
pub fn pos_on_rail(chunks: &ChunkStore, table: BlockStateTable, pos: DVec3) -> Option<DVec3> {
    let ([xt, yt, zt], shape) = rail_cell(chunks, table, pos)?;
    let (exit0, exit1) = shape.exits();
    let point = |exit: [i32; 3]| {
        DVec3::new(
            f64::from(xt) + 0.5 + f64::from(exit[0]) * 0.5,
            f64::from(yt) + 0.0625 + f64::from(exit[1]) * 0.5,
            f64::from(zt) + 0.5 + f64::from(exit[2]) * 0.5,
        )
    };
    let (from, to) = (point(exit0), point(exit1));
    let delta = DVec3::new(to.x - from.x, (to.y - from.y) * 2.0, to.z - from.z);
    let progress = if delta.x == 0.0 {
        pos.z - f64::from(zt)
    } else if delta.z == 0.0 {
        pos.x - f64::from(xt)
    } else {
        ((pos.x - from.x) * delta.x + (pos.z - from.z) * delta.z) * 2.0
    };
    let mut on_rail = from + delta * progress;
    if delta.y < 0.0 {
        on_rail.y += 1.0;
    } else if delta.y > 0.0 {
        on_rail.y += 0.5;
    }
    Some(on_rail)
}

/// `OldMinecartBehavior.getPosOffs`: the point `offs` along the rail from
/// where `pos` lies on it.
pub fn pos_offset_on_rail(
    chunks: &ChunkStore,
    table: BlockStateTable,
    pos: DVec3,
    offs: f64,
) -> Option<DVec3> {
    let ([xt, yt, zt], shape) = rail_cell(chunks, table, pos)?;
    let (exit0, exit1) = shape.exits();
    let mut y = f64::from(yt);
    if shape.is_slope() {
        y += 1.0;
    }
    let along = DVec3::new(
        f64::from(exit1[0] - exit0[0]),
        0.0,
        f64::from(exit1[2] - exit0[2]),
    )
    .normalize();
    let x = pos.x + along.x * offs;
    let z = pos.z + along.z * offs;
    let (dx, dz) = ((x.floor() as i32) - xt, (z.floor() as i32) - zt);
    for exit in [exit0, exit1] {
        if exit[1] != 0 && dx == exit[0] && dz == exit[2] {
            y += f64::from(exit[1]);
            break;
        }
    }
    pos_on_rail(chunks, table, DVec3::new(x, y, z))
}

/// `AbstractMinecartRenderer.oldExtractState`: where the cart sits on its
/// rail and the points half a cart ahead of and behind it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RailPoints {
    pub on_rail: DVec3,
    pub front: DVec3,
    pub back: DVec3,
}

/// `oldExtractState`'s `HALF_LENGTH`.
const HALF_LENGTH: f64 = 0.3_f32 as f64;

pub fn rail_points(chunks: &ChunkStore, table: BlockStateTable, pos: DVec3) -> Option<RailPoints> {
    let on_rail = pos_on_rail(chunks, table, pos)?;
    Some(RailPoints {
        on_rail,
        front: pos_offset_on_rail(chunks, table, pos, HALF_LENGTH).unwrap_or(on_rail),
        back: pos_offset_on_rail(chunks, table, pos, -HALF_LENGTH).unwrap_or(on_rail),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(shape: &str) -> (ChunkStore, BlockStateTable) {
        let chunks = ChunkStore::with_origin_chunk();
        let table = BlockStateTable::native();
        let rail = table.find_state("rail", &[("shape", shape)]);
        chunks.set_block_state(3, 64, 3, rail, table);
        (chunks, table)
    }

    /// `getPos` puts a cart over a straight rail on its centre line, a
    /// sixteenth above the cell.
    #[test]
    fn a_cart_sits_on_the_centre_of_a_straight_rail() {
        let (chunks, table) = track("east_west");
        let at = pos_on_rail(&chunks, table, DVec3::new(3.5, 64.1, 3.2)).unwrap();
        assert_eq!(at, DVec3::new(3.5, 64.0625, 3.5));
        assert_eq!(
            pos_on_rail(&chunks, table, DVec3::new(8.5, 64.0, 3.5)),
            None
        );
    }

    /// A slope lifts the point by how far along it the cart is.
    #[test]
    fn a_cart_on_a_slope_rides_its_height() {
        let (chunks, table) = track("ascending_east");
        let at = pos_on_rail(&chunks, table, DVec3::new(3.5, 64.2, 3.5)).unwrap();
        assert!((at.y - 64.5625).abs() < 1e-9);
    }

    /// The cart's ends sit 0.3 either side of it along the rail.
    #[test]
    fn the_ends_lie_along_the_rail() {
        let (chunks, table) = track("east_west");
        let points = rail_points(&chunks, table, DVec3::new(3.5, 64.0625, 3.5)).unwrap();
        assert!((points.front.x - 3.8).abs() < 1e-6 && (points.back.x - 3.2).abs() < 1e-6);
        assert_eq!(points.front.y, points.back.y);
    }

    #[test]
    fn a_minecart_shows_what_its_kind_carries() {
        let table = BlockStateTable::native();
        let mut state = MinecartState::new(EntityKind::FurnaceMinecart);
        let shows = |state: &MinecartState, kind| {
            state
                .display_state(kind, table)
                .map(|s| table.block_state_data(s).id().to_owned())
        };
        assert_eq!(shows(&state, EntityKind::Minecart), None);
        assert_eq!(
            shows(&state, EntityKind::HopperMinecart).as_deref(),
            Some("hopper")
        );
        assert_eq!(
            shows(&state, EntityKind::FurnaceMinecart).as_deref(),
            Some("furnace")
        );
        let unlit = state.display_state(EntityKind::FurnaceMinecart, table);
        state.has_fuel = true;
        assert_ne!(
            state.display_state(EntityKind::FurnaceMinecart, table),
            unlit
        );
        assert_eq!(default_display_offset(EntityKind::ChestMinecart), 8);
    }

    /// Before 1.20.5 the shown block was an int and a flag beside it.
    #[test]
    fn a_legacy_cart_shows_its_block_only_when_flagged() {
        let table = BlockStateTable::native();
        let stone = table.find_state("stone", &[]);
        let mut state = MinecartState::new(EntityKind::Minecart);
        state.set_legacy_block(u32::from(stone));
        assert_eq!(state.custom_display, None);
        state.set_legacy_custom(true);
        assert_eq!(state.custom_display, Some(u32::from(stone)));
    }
}
