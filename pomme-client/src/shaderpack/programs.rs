//! The programs a pack can supply, and Iris's fallback chain between the
//! `gbuffers_*` ones.

/// A geometry program milestone 1 draws with, or one of their fallbacks.
// TODO: the clouds, hand, weather and glint programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Gbuffers {
    Basic,
    Textured,
    TexturedLit,
    Terrain,
    Block,
    Entities,
    EntitiesTrans,
    SpiderEyes,
    Water,
    SkyBasic,
    SkyTextured,
    Particles,
    ParticlesTrans,
}

impl Gbuffers {
    pub fn name(self) -> &'static str {
        match self {
            Self::Basic => "gbuffers_basic",
            Self::Textured => "gbuffers_textured",
            Self::TexturedLit => "gbuffers_textured_lit",
            Self::Terrain => "gbuffers_terrain",
            Self::Block => "gbuffers_block",
            Self::Entities => "gbuffers_entities",
            Self::EntitiesTrans => "gbuffers_entities_translucent",
            Self::SpiderEyes => "gbuffers_spidereyes",
            Self::Water => "gbuffers_water",
            Self::SkyBasic => "gbuffers_skybasic",
            Self::SkyTextured => "gbuffers_skytextured",
            Self::Particles => "gbuffers_particles",
            Self::ParticlesTrans => "gbuffers_particles_translucent",
        }
    }

    /// Iris's `ProgramId` fallback: the program used when this one is
    /// missing or disabled.
    pub fn fallback(self) -> Option<Self> {
        Some(match self {
            Self::Basic => return None,
            Self::Textured | Self::SkyBasic => Self::Basic,
            Self::TexturedLit | Self::SkyTextured | Self::SpiderEyes => Self::Textured,
            Self::Terrain | Self::Entities | Self::Particles => Self::TexturedLit,
            Self::EntitiesTrans => Self::Entities,
            Self::ParticlesTrans => Self::Particles,
            Self::Block | Self::Water => Self::Terrain,
        })
    }
}

/// Iris's full-screen stages: `prepare*` before the gbuffers, `deferred*`
/// after the opaque ones and `composite*` after them all.
// TODO: Iris's `begin*`, after the clear, and `shadowcomp*`, after the
// shadow pass.
#[derive(Clone, Copy)]
pub enum Stage {
    Prepare,
    Deferred,
    Composite,
}

impl Stage {
    pub const ALL: [Self; 3] = [Self::Prepare, Self::Deferred, Self::Composite];

    /// The stage's program names, `deferred`, `deferred1`... in run order.
    pub fn names(self) -> impl Iterator<Item = String> {
        let prefix = match self {
            Self::Prepare => "prepare",
            Self::Deferred => "deferred",
            Self::Composite => "composite",
        };
        std::iter::once(prefix.to_owned()).chain((1..100).map(move |i| format!("{prefix}{i}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_chain_ends_at_basic() {
        for program in [
            Gbuffers::Terrain,
            Gbuffers::Block,
            Gbuffers::Entities,
            Gbuffers::EntitiesTrans,
            Gbuffers::SpiderEyes,
            Gbuffers::Water,
            Gbuffers::SkyBasic,
            Gbuffers::SkyTextured,
            Gbuffers::Particles,
            Gbuffers::ParticlesTrans,
        ] {
            let mut at = program;
            while let Some(next) = at.fallback() {
                at = next;
            }
            assert_eq!(at, Gbuffers::Basic);
        }
        assert_eq!(Gbuffers::Water.fallback(), Some(Gbuffers::Terrain));
        assert_eq!(Gbuffers::Terrain.fallback(), Some(Gbuffers::TexturedLit));
        assert_eq!(Gbuffers::SkyTextured.fallback(), Some(Gbuffers::Textured));
        assert_eq!(Gbuffers::EntitiesTrans.fallback(), Some(Gbuffers::Entities));
        assert_eq!(Gbuffers::SpiderEyes.fallback(), Some(Gbuffers::Textured));
        assert_eq!(
            Gbuffers::ParticlesTrans.fallback(),
            Some(Gbuffers::Particles)
        );
        assert_eq!(Gbuffers::Particles.fallback(), Some(Gbuffers::TexturedLit));
    }
}
