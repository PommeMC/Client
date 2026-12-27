//! Gives an older server's synced registries what vanilla has since moved
//! into them, from the native version's pack: environment attributes and
//! timelines (1.21.11) and world clocks (26.1).

use pomme_registry::identifier::Identifier;
use simdnbt::owned::{NbtCompound, NbtList, NbtTag};

use crate::net::environment_wire::{DIMENSION_TYPE_REGISTRY, TIMELINE_REGISTRY};
use crate::net::known_packs::native_entries;
use crate::net::registry_holder::RegistryHolder;

const LAST_WITHOUT_ATTRIBUTES: i32 = 773;
const LAST_WITHOUT_CLOCKS: i32 = 774;

const BIOME_REGISTRY: &str = "minecraft:worldgen/biome";
const CLOCK_REGISTRY: &str = "minecraft:world_clock";
const OVERWORLD_CLOCK: &str = "minecraft:overworld";
const OVERWORLD_TIMELINES: [&str; 2] = ["minecraft:day", "minecraft:moon"];

/// Their old sky and fog colours were dimmed or unused by the End's renderer,
/// which the dimension type's attributes now cover.
const END_BIOMES: [&str; 5] = [
    "minecraft:the_end",
    "minecraft:end_highlands",
    "minecraft:end_midlands",
    "minecraft:small_end_islands",
    "minecraft:end_barrens",
];

pub(in crate::net) fn upgrade(protocol: i32, registries: &mut RegistryHolder) {
    if protocol > LAST_WITHOUT_CLOCKS {
        return;
    }
    let legacy = protocol <= LAST_WITHOUT_ATTRIBUTES;
    // Order matters: the translated `set_time` sends the overworld as clock 0.
    append_native(
        registries,
        CLOCK_REGISTRY,
        &[OVERWORLD_CLOCK, "minecraft:the_end"],
    );
    if legacy {
        append_native(registries, TIMELINE_REGISTRY, &OVERWORLD_TIMELINES);
        upgrade_biomes(registries);
    }
    let Some(dimensions) = registries.get_mut(&DIMENSION_TYPE_REGISTRY.into()) else {
        return;
    };
    for dimension in dimensions.map.values_mut() {
        if legacy {
            upgrade_dimension(dimension);
        }
        let fixed = dimension.contains("fixed_time")
            || dimension.byte("has_fixed_time").is_some_and(|b| b != 0);
        if !fixed && !dimension.contains("default_clock") {
            dimension.insert("default_clock", OVERWORLD_CLOCK);
        }
    }
}

fn append_native(registries: &mut RegistryHolder, registry: &str, ids: &[&str]) {
    registries.append(registry.into(), native_entries(registry, ids));
}

/// The old `effects` field named the client-side rules the native dimension
/// type of the same name now spells out.
fn upgrade_dimension(dimension: &mut NbtCompound) {
    let effects = dimension.string("effects").map(|name| name.to_string());
    let kind = effects
        .as_deref()
        .filter(|&name| matches!(name, "minecraft:the_nether" | "minecraft:the_end"))
        .unwrap_or("minecraft:overworld");
    let Some((_, Some(native))) = native_entries(DIMENSION_TYPE_REGISTRY, &[kind]).pop() else {
        return;
    };
    for key in ["skybox", "cardinal_light"] {
        if let Some(tag) = native.get(key) {
            dimension.insert(key, tag.clone());
        }
    }
    let mut attributes = native.compound("attributes").cloned().unwrap_or_default();
    let flag = |key: &str| dimension.byte(key).is_some_and(|b| b != 0);
    for (attribute, value) in [
        ("minecraft:gameplay/piglins_zombify", !flag("piglin_safe")),
        ("minecraft:gameplay/water_evaporates", flag("ultrawarm")),
    ] {
        attributes.remove(attribute);
        attributes.insert(attribute, NbtTag::Byte(value.into()));
    }
    dimension.insert("attributes", NbtTag::Compound(attributes));
    if kind == "minecraft:overworld" {
        let timelines = OVERWORLD_TIMELINES.map(Into::into).to_vec();
        dimension.insert("timelines", NbtTag::List(NbtList::String(timelines)));
    }
}

/// A biome's colours moved from `effects` to `attributes`.
fn upgrade_biomes(registries: &mut RegistryHolder) {
    let Some(biomes) = registries.get_mut(&BIOME_REGISTRY.into()) else {
        return;
    };
    let end_biomes = END_BIOMES.map(Identifier::new);
    for (id, biome) in &mut biomes.map {
        if end_biomes.contains(id) {
            continue;
        }
        let Some(effects) = biome.compound("effects") else {
            continue;
        };
        let mut attributes = NbtCompound::new();
        for (old, attribute) in [
            ("sky_color", "minecraft:visual/sky_color"),
            ("fog_color", "minecraft:visual/fog_color"),
        ] {
            if let Some(color) = effects.get(old) {
                attributes.insert(attribute, color.clone());
            }
        }
        biome.insert("attributes", NbtTag::Compound(attributes));
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;
    use crate::net::environment_wire::environment;
    use crate::world::environment::{BiomeWeights, EnvAttributes, rgb_hex};

    fn compound(entries: &[(&str, NbtTag)]) -> NbtCompound {
        let mut compound = NbtCompound::new();
        for (key, tag) in entries {
            compound.insert(*key, tag.clone());
        }
        compound
    }

    /// A 1.20.1 server's plains and one dimension type, upgraded.
    fn upgraded(protocol: i32, dimension: &[(&str, NbtTag)]) -> (RegistryHolder, NbtCompound) {
        let mut registries = RegistryHolder::default();
        let effects = compound(&[
            ("sky_color", NbtTag::Int(0x78A7FF)),
            ("fog_color", NbtTag::Int(0xC0D8FF)),
        ]);
        let plains = compound(&[("effects", NbtTag::Compound(effects))]);
        registries.append(
            BIOME_REGISTRY.into(),
            vec![("minecraft:plains".into(), Some(plains))],
        );
        registries.append(
            DIMENSION_TYPE_REGISTRY.into(),
            vec![("minecraft:dimension".into(), Some(compound(dimension)))],
        );
        upgrade(protocol, &mut registries);
        let (_, dimension) = registries
            .entry(&DIMENSION_TYPE_REGISTRY.into(), 0)
            .unwrap();
        let dimension = dimension.clone();
        (registries, dimension)
    }

    fn resolve(registries: &RegistryHolder, dimension: &NbtCompound, ticks: i64) -> EnvAttributes {
        let plains = BiomeWeights::sample(glam::DVec3::ZERO, |_, _, _| 0);
        environment(dimension, registries, true).resolve(ticks, &plains, 0.0, 0.0, false)
    }

    fn effects(name: &str) -> (&'static str, NbtTag) {
        ("effects", NbtTag::String(name.into()))
    }

    #[test]
    fn a_1_20_1_overworld_gets_its_sky_and_day_cycle() {
        let (registries, dimension) = upgraded(763, &[effects("minecraft:overworld")]);
        let noon = resolve(&registries, &dimension, 6000);
        assert_eq!(noon.sky_color, rgb_hex(0x78A7FF));
        assert_eq!(noon.fog_color, rgb_hex(0xC0D8FF));
        assert_eq!(
            resolve(&registries, &dimension, 18000).sky_color,
            Vec3::ZERO
        );
        assert_eq!(
            dimension.string("default_clock").unwrap().to_str(),
            OVERWORLD_CLOCK
        );
        assert!(
            registries
                .get(&CLOCK_REGISTRY.into())
                .is_some_and(|clocks| clocks.map.len() == 2)
        );
    }

    #[test]
    fn a_1_20_1_nether_takes_the_native_look_and_no_clock() {
        let (_, dimension) = upgraded(
            763,
            &[
                effects("minecraft:the_nether"),
                ("fixed_time", NbtTag::Long(18000)),
                ("piglin_safe", NbtTag::Byte(1)),
            ],
        );
        assert_eq!(
            dimension.string("cardinal_light").unwrap().to_str(),
            "nether"
        );
        assert_eq!(dimension.string("skybox").unwrap().to_str(), "none");
        assert!(dimension.string("default_clock").is_none());
        let attributes = dimension.compound("attributes").unwrap();
        assert_eq!(
            attributes.byte("minecraft:gameplay/piglins_zombify"),
            Some(0)
        );
    }

    #[test]
    fn newer_servers_keep_what_they_sent() {
        let (_, clockless) = upgraded(774, &[]);
        assert!(clockless.compound("attributes").is_none());
        assert!(clockless.string("default_clock").is_some());
        let (registries, native) = upgraded(775, &[]);
        assert!(native.string("default_clock").is_none());
        assert!(registries.get(&CLOCK_REGISTRY.into()).is_none());
    }
}
