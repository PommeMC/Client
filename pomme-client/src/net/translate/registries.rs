//! Gives an older server's synced registries what vanilla has since moved
//! into them, from the native version's pack: environment attributes and
//! timelines (1.21.11) and world clocks (26.1).

use pomme_registry::identifier::Identifier;
use simdnbt::owned::{NbtCompound, NbtList, NbtTag};

use crate::net::connection::BIOME_REGISTRY;
use crate::net::environment_wire::{
    DIMENSION_TYPE_REGISTRY, PIGLINS_ZOMBIFY, TIMELINE_REGISTRY, compound,
};
use crate::net::known_packs::native_entries;
use crate::net::lifecycle_wire::CLOCK_REGISTRY;
use crate::net::registry_holder::RegistryHolder;
use crate::world::environment::EnvAttribute;

const LAST_WITHOUT_ATTRIBUTES: i32 = 773;
const LAST_WITHOUT_CLOCKS: i32 = 774;

const OVERWORLD_CLOCK: &str = "minecraft:overworld";
const OVERWORLD_TIMELINES: [&str; 2] = ["minecraft:day", "minecraft:moon"];

const NETHER_TIMELINE: &str = "pomme:old_nether";
const END_TIMELINE: &str = "pomme:old_end";
/// `EndEffects.getBrightnessDependentFogColor`.
const END_FOG_SCALE: f32 = 0.15;

pub(in crate::net) fn upgrade(protocol: i32, registries: &mut RegistryHolder) {
    if protocol > LAST_WITHOUT_CLOCKS {
        return;
    }
    let legacy = protocol <= LAST_WITHOUT_ATTRIBUTES;
    // Order matters: the translated `set_time` sends the overworld as clock 0.
    registries.append(
        CLOCK_REGISTRY.into(),
        native_entries(CLOCK_REGISTRY, &[OVERWORLD_CLOCK, "minecraft:the_end"]),
    );
    if legacy {
        append_timelines(registries);
        upgrade_biomes(registries);
    }
    let Some(dimensions) = registries.get_mut(&DIMENSION_TYPE_REGISTRY.into()) else {
        return;
    };
    for dimension in dimensions.map.values_mut() {
        if legacy {
            upgrade_dimension(dimension);
        }
        // 1.21.11's `has_fixed_time` doesn't stop its timelines, which read the
        // level's day time.
        if !dimension.contains("fixed_time") && !dimension.contains("default_clock") {
            dimension.insert("default_clock", OVERWORLD_CLOCK);
        }
    }
}

/// The overworld's timelines, and ones that dim the sky by the time of day in
/// the nether and the end, as `ClientLevel.getSkyColor` did in every dimension.
fn append_timelines(registries: &mut RegistryHolder) {
    let sky_color = EnvAttribute::SkyColor.id();
    let mut timelines = native_entries(TIMELINE_REGISTRY, &OVERWORLD_TIMELINES);
    let day = timelines.first().and_then(|(_, day)| day.as_ref());
    if let Some(day) = day
        && let Some(sky) = day.compound("tracks").and_then(|t| t.get(sky_color))
        && let Some(period) = day.get("period_ticks")
    {
        let timeline = |tracks: Vec<(&str, NbtTag)>| {
            compound(vec![
                ("period_ticks", period.clone()),
                ("tracks", NbtTag::Compound(compound(tracks))),
            ])
        };
        let keyframe = compound(vec![
            ("ticks", NbtTag::Int(0)),
            (
                "value",
                NbtTag::List(NbtList::Float(vec![END_FOG_SCALE; 3])),
            ),
        ]);
        let fog = compound(vec![
            ("modifier", NbtTag::String("multiply".into())),
            ("keyframes", NbtTag::List(NbtList::Compound(vec![keyframe]))),
        ]);
        let nether = timeline(vec![(sky_color, sky.clone())]);
        let end = timeline(vec![
            (sky_color, sky.clone()),
            (EnvAttribute::FogColor.id(), NbtTag::Compound(fog)),
        ]);
        timelines.push((Identifier::new(NETHER_TIMELINE), Some(nether)));
        timelines.push((Identifier::new(END_TIMELINE), Some(end)));
    }
    registries.append(TIMELINE_REGISTRY.into(), timelines);
}

/// The old `effects` field named the client-side rules the native dimension
/// type of the same name now spells out.
fn upgrade_dimension(dimension: &mut NbtCompound) {
    let effects = dimension.string("effects").map(|name| name.to_string());
    let (kind, timelines): (_, &[&str]) = match effects.as_deref() {
        Some(nether @ "minecraft:the_nether") => (nether, &[NETHER_TIMELINE]),
        Some(end @ "minecraft:the_end") => (end, &[END_TIMELINE]),
        _ => ("minecraft:overworld", &OVERWORLD_TIMELINES),
    };
    let Some((_, Some(native))) = native_entries(DIMENSION_TYPE_REGISTRY, &[kind]).pop() else {
        return;
    };
    for key in ["skybox", "cardinal_light"] {
        if let Some(tag) = native.get(key) {
            dimension.insert(key, tag.clone());
        }
    }
    let mut attributes = native.compound("attributes").cloned().unwrap_or_default();
    let piglin_safe = dimension.byte("piglin_safe").is_some_and(|b| b != 0);
    attributes.remove(PIGLINS_ZOMBIFY);
    attributes.insert(PIGLINS_ZOMBIFY, NbtTag::Byte((!piglin_safe).into()));
    dimension.insert("attributes", NbtTag::Compound(attributes));
    let timelines = timelines.iter().map(|&id| id.into()).collect();
    dimension.insert("timelines", NbtTag::List(NbtList::String(timelines)));
}

/// A biome's colours moved from `effects` to `attributes`.
fn upgrade_biomes(registries: &mut RegistryHolder) {
    let Some(biomes) = registries.get_mut(&BIOME_REGISTRY.into()) else {
        return;
    };
    for biome in biomes.map.values_mut() {
        let Some(effects) = biome.compound("effects") else {
            continue;
        };
        let mut attributes = NbtCompound::new();
        for (old, attribute) in [
            ("sky_color", EnvAttribute::SkyColor),
            ("fog_color", EnvAttribute::FogColor),
        ] {
            if let Some(color) = effects.get(old) {
                attributes.insert(attribute.id(), color.clone());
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

    fn upgraded(protocol: i32, dimension: &[(&str, NbtTag)]) -> (RegistryHolder, NbtCompound) {
        upgraded_with_biome(protocol, 0x78A7FF, 0xC0D8FF, dimension)
    }

    fn upgraded_with_biome(
        protocol: i32,
        sky_color: i32,
        fog_color: i32,
        dimension: &[(&str, NbtTag)],
    ) -> (RegistryHolder, NbtCompound) {
        let mut registries = RegistryHolder::default();
        let effects = compound(vec![
            ("sky_color", NbtTag::Int(sky_color)),
            ("fog_color", NbtTag::Int(fog_color)),
        ]);
        let biome = compound(vec![("effects", NbtTag::Compound(effects))]);
        registries.append(
            BIOME_REGISTRY.into(),
            vec![("minecraft:biome".into(), Some(biome))],
        );
        registries.append(
            DIMENSION_TYPE_REGISTRY.into(),
            vec![(
                "minecraft:dimension".into(),
                Some(compound(dimension.to_vec())),
            )],
        );
        upgrade(protocol, &mut registries);
        let (_, dimension) = registries
            .entry(&DIMENSION_TYPE_REGISTRY.into(), 0)
            .unwrap();
        let dimension = dimension.clone();
        (registries, dimension)
    }

    fn resolve(registries: &RegistryHolder, dimension: &NbtCompound, ticks: i64) -> EnvAttributes {
        let biome = BiomeWeights::sample(glam::DVec3::ZERO, |_, _, _| 0);
        environment(dimension, registries, true).resolve(ticks, &biome, 0.0, 0.0, false)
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
        assert_eq!(attributes.byte(PIGLINS_ZOMBIFY), Some(0));
    }

    #[test]
    fn the_nethers_fixed_night_blackens_its_biomes_sky() {
        let (registries, dimension) = upgraded_with_biome(
            763,
            0x6EB1FF,
            0x330808,
            &[
                effects("minecraft:the_nether"),
                ("fixed_time", NbtTag::Long(18000)),
            ],
        );
        let nether = resolve(&registries, &dimension, 18000);
        assert_eq!(nether.sky_color, Vec3::ZERO);
        assert_eq!(nether.fog_color, rgb_hex(0x330808));
    }

    #[test]
    fn the_end_dims_any_biomes_fog() {
        let (registries, dimension) = upgraded_with_biome(
            763,
            0,
            0xA080A0,
            &[
                effects("minecraft:the_end"),
                ("fixed_time", NbtTag::Long(6000)),
            ],
        );
        let end = resolve(&registries, &dimension, 6000);
        assert_eq!(end.sky_color, Vec3::ZERO);
        assert!(
            end.fog_color
                .abs_diff_eq(rgb_hex(0xA080A0) * END_FOG_SCALE, 1e-6)
        );
    }

    #[test]
    fn newer_servers_keep_what_they_sent() {
        let (_, clockless) = upgraded(774, &[("has_fixed_time", NbtTag::Byte(1))]);
        assert!(clockless.compound("attributes").is_none());
        assert!(clockless.string("default_clock").is_some());
        let (registries, native) = upgraded(775, &[]);
        assert!(native.string("default_clock").is_none());
        assert!(registries.get(&CLOCK_REGISTRY.into()).is_none());
    }
}
