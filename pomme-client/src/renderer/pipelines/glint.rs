//! The enchantment glint: which stacks have it, and how each mesh and frame
//! maps the glint textures over itself.

use pomme_item::ItemStackData;
use pomme_item::components::{EnchantmentGlintOverride, Enchantments};
use pomme_registry::builtin::{DataComponentKind, ItemKind};

/// `TextureTransform`'s glint scales, per unit of texture coordinates.
const ITEM_SCALE: f32 = 8.0;
const ENTITY_SCALE: f32 = 0.5;
const ARMOR_SCALE: f32 = 0.16;

/// What entity.vert reads per instance: the texture scale, then 1 to sample
/// the armor sheet rather than the item one.
pub const NO_ENTITY_GLINT: [f32; 4] = [0.0; 4];
/// `entitySolidGlint`.
pub const SOLID_ENTITY_GLINT: [f32; 4] = [ENTITY_SCALE, 0.0, 0.0, 0.0];
/// `armorCutoutNoCullGlint`.
pub const ARMOR_GLINT: [f32; 4] = [ARMOR_SCALE, 1.0, 0.0, 0.0];

/// The sizes of the vanilla textures an item mesh's UVs index: the glint
/// follows the UVs, so pomme's own atlas has to be read in these terms.
const ITEMS_ATLAS: [f32; 2] = [1024.0, 512.0];
const BLOCKS_ATLAS: [f32; 2] = [2048.0, 2048.0];
const SHIELD_ATLAS: [f32; 2] = [1024.0, 512.0];
const TRIDENT_TEXTURE: [f32; 2] = [32.0, 32.0];

/// `ItemStackRenderState.FoilType`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Foil {
    #[default]
    None,
    Standard,
    /// Compasses and clocks: the glint lies flat on the item's faces rather
    /// than following their UVs.
    Special,
}

impl Foil {
    pub fn of(stack: &ItemStackData) -> Self {
        if !has_foil(stack) {
            Self::None
        } else if matches!(
            stack.kind,
            ItemKind::Compass | ItemKind::RecoveryCompass | ItemKind::Clock
        ) {
            Self::Special
        } else {
            Self::Standard
        }
    }

    /// A copy's glint as item_glint.glsl reads it, over a mesh that maps a
    /// standard one as `per_texel`; `decal_scale` is `computeFoilDecalPose`'s.
    pub fn instance(self, per_texel: [f32; 2], decal_scale: f32) -> [f32; 2] {
        match self {
            Self::None => [0.0, 0.0],
            Self::Standard => per_texel,
            Self::Special => [-1.0 / decal_scale, 0.0],
        }
    }
}

/// `ItemStack.hasFoil`.
// TODO: servers before 1.20.5 send stacks whose NBT `read_old_item` drops,
// enchantments included.
pub fn has_foil(stack: &ItemStackData) -> bool {
    if let Some(glint) = stack.component::<EnchantmentGlintOverride>() {
        return glint.glint;
    }
    stack
        .component::<Enchantments>()
        .is_some_and(|enchantments| !enchantments.is_empty())
        || (stack.kind == ItemKind::Compass
            && stack
                .component_bytes(DataComponentKind::LodestoneTracker)
                .is_some())
}

/// What one texel of the atlas moves the glint by, for a mesh sampling
/// `texture`; zero for a special model vanilla draws without one.
pub fn per_texel(texture: &str) -> [f32; 2] {
    let (scale, size) = if texture.starts_with("entity/trident") {
        (ENTITY_SCALE, TRIDENT_TEXTURE)
    } else if texture.starts_with("entity/shield") {
        (ENTITY_SCALE, SHIELD_ATLAS)
    } else if texture.starts_with("entity/") {
        return [0.0, 0.0];
    } else if texture.starts_with("item/") {
        (ITEM_SCALE, ITEMS_ATLAS)
    } else {
        (ITEM_SCALE, BLOCKS_ATLAS)
    };
    [scale / size[0], scale / size[1]]
}

/// The frame's glint, as `CameraUniform` carries it:
/// `setupGlintTexturing`'s scroll, then `GlintAlpha`.
pub fn frame_uniform(millis: u64, speed: f32, strength: f32) -> [f32; 4] {
    let millis = (millis as f64 * f64::from(speed) * 8.0) as u64;
    let scroll = |period: u64| (millis % period) as f32 / period as f32;
    [-scroll(110_000), scroll(30_000), strength, 0.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foil_comes_from_the_override_then_the_enchantments() {
        let sword = ItemStackData::new(ItemKind::DiamondSword, 1);
        assert_eq!(Foil::of(&sword), Foil::None);
        let apple = ItemStackData::new(ItemKind::EnchantedGoldenApple, 1);
        assert_eq!(Foil::of(&apple), Foil::Standard);
        let plain = apple.with(&EnchantmentGlintOverride { glint: false });
        assert_eq!(Foil::of(&plain), Foil::None);
        let clock =
            ItemStackData::new(ItemKind::Clock, 1).with(&EnchantmentGlintOverride { glint: true });
        assert_eq!(Foil::of(&clock), Foil::Special);
    }

    #[test]
    fn the_scroll_wraps_each_axis_on_its_own_period() {
        assert_eq!(frame_uniform(0, 0.5, 0.75), [-0.0, 0.0, 0.75, 0.0]);
        // 30000 scaled milliseconds at speed 0.5.
        let [x, y, ..] = frame_uniform(7_500, 0.5, 0.75);
        assert_eq!((x, y), (-30_000.0 / 110_000.0, 0.0));
    }
}
