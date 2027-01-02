//! Particles: a port of vanilla `TerrainParticle`, `BreakingItemParticle`,
//! `EndRodParticle`, `Particle`, `ClientLevel.addDestroyBlockEffect`, and the
//! `ClientboundLevelParticles` spawn path.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DVec3, dvec3};
use pomme_block::BlockState;

use crate::entity::display::argb_lerp;
use crate::physics::aabb::Aabb;
use crate::physics::block_shape::{self, CollisionContext, LocalBox};
use crate::physics::collision::resolve_collision;
use crate::position::{BlockPos, ChunkPos};
use crate::renderer::ParticleQuad;
use crate::renderer::chunk::atlas::{AtlasRegion, AtlasUVMap};
use crate::renderer::chunk::block_lighter::{self, LightLevels, WorldLight};
use crate::renderer::chunk::mesher::{
    BiomeClimate, Colormap, blend_color, dry_foliage_color, foliage_color, grass_color, int_to_rgb,
    tint_sample_y,
};
use crate::renderer::pipelines::particle::MAX_PARTICLE_QUADS as MAX_PARTICLES;
use crate::util;
use crate::world::block::render_assets::{BlockRenderView, Tint};
use crate::world::block::{BlockStateTable, FluidKind};
use crate::world::chunk::ChunkStore;

/// Vanilla `ParticleGroup.RESERVOIR_START` — above this, new particles are
/// probabilistically dropped.
const RESERVOIR_START: usize = 12288;
/// Vanilla `Particle.MAXIMUM_COLLISION_VELOCITY_SQUARED` (100²).
const MAX_COLLISION_VELOCITY_SQ: f64 = 10000.0;
/// Terrain particles use the default 0.2-wide, 0.2-tall bounding box.
const HALF_WIDTH: f64 = 0.1;
/// `BubbleParticle`'s `setSize(0.02F, 0.02F)`.
const BUBBLE_HALF_WIDTH: f64 = 0.01;
/// `GustParticle.SmallProvider`'s `scale(0.15F)`.
const GUST_SMALL_SCALE: f32 = 0.15;

enum Kind {
    /// `TerrainParticle` / `BreakingItemParticle`: collision physics,
    /// world-lit, fixed sprite, opaque layer.
    Terrain,
    /// `EndRodParticle` (a `SimpleAnimatedParticle`): no collision,
    /// full-bright, 8-frame animation, fades after half-life, translucent
    /// layer.
    EndRod,
    /// `SmokeParticle` (a `BaseAshSmokeParticle`): collision physics,
    /// world-lit, an 8-frame animation by age, opaque layer, and a quad that
    /// grows over its first 1/32 of life.
    Smoke,
    /// `HugeExplosionParticle`: no motion, full-bright, a 16-frame animation
    /// by age, opaque layer.
    Explosion,
    /// `ExplodeParticle` (the `poof`): collision physics, world-lit, an
    /// 8-frame animation by age, opaque layer, drifting up on its negative
    /// gravity.
    Poof,
    /// `FlyTowardsPositionParticle` (the `nautilus`): no collision, drawn
    /// along a curve to the point it was given, opaque.
    FlyTowards,
    /// `FlameParticle` (a `RisingParticle`): no collision, a fixed sprite,
    /// a quad that shrinks over its life and block light that rises with it,
    /// opaque layer.
    Flame,
    /// `CritParticle`: no collision, world-lit, a fixed sprite that yellows
    /// as it ages, opaque layer.
    Crit,
    /// `BubbleParticle`: a 0.02 box with collision, world-lit, opaque layer,
    /// rising until it leaves water.
    Bubble,
    /// `DragonBreathParticle`: no collision, world-lit, a 3-frame animation by
    /// age, opaque layer, and smoke's quad that grows in.
    DragonBreath,
    /// `GustParticle`: no motion, full-bright, a 12-frame animation by age
    /// (7 for the small one), opaque layer.
    Gust,
    SmallGust,
    /// `FlyStraightTowardsParticle` (the `ominous_spawning`): no collision,
    /// block light 15, a straight path to the point it was given, its color
    /// fading to white, opaque.
    FlyStraight,
    /// `DustParticle` over `DustParticleBase` (a `SingleQuadParticle`):
    /// collision physics, world-lit, an 8-frame animation by age, opaque
    /// layer, and a quad that grows over its first 1/32 of life.
    Dust,
}

impl Kind {
    /// Half the width of the particle's bounding box.
    fn half_width(&self) -> f64 {
        match self {
            Kind::Bubble => BUBBLE_HALF_WIDTH,
            _ => HALF_WIDTH,
        }
    }

    /// Vanilla `SingleQuadParticle.getLayer`.
    fn translucent(&self) -> bool {
        matches!(self, Kind::EndRod)
    }
}

pub struct Particle {
    kind: Kind,
    /// Bounding-box bottom-center, like vanilla `Particle.setPos`.
    pos: DVec3,
    /// The bounding box's place while `pos` is off it: `RisingParticle`
    /// moves the position but not the box, and the first `move` goes on
    /// from the box.
    box_pos: Option<DVec3>,
    prev_pos: DVec3,
    vel: DVec3,
    age: i32,
    lifetime: i32,
    on_ground: bool,
    stopped_by_collision: bool,
    /// Vanilla `Particle.gravity` and `friction`.
    gravity: f64,
    friction: f64,
    /// Vanilla `Particle.speedUpWhenYMotionIsBlocked`.
    speed_up_when_y_blocked: bool,
    /// Vanilla `quadSize`; the billboard spans twice this.
    size: f32,
    u0: f32,
    u1: f32,
    v0: f32,
    v1: f32,
    color: [f32; 3],
    alpha: f32,
    /// Vanilla `FlyTowardsPositionParticle.xStart`..: where it flies to.
    start: DVec3,
}

impl Particle {
    /// Vanilla `Particle`'s 4-argument constructor with `SingleQuadParticle`'s
    /// quad size, white and opaque; each kind's constructor sets the rest.
    fn base(kind: Kind, pos: DVec3, vel: DVec3) -> Self {
        Self {
            kind,
            pos,
            box_pos: None,
            prev_pos: pos,
            vel,
            age: 0,
            lifetime: (4.0 / (fastrand::f32() * 0.9 + 0.1)) as i32,
            on_ground: false,
            stopped_by_collision: false,
            gravity: 0.0,
            friction: 0.98,
            speed_up_when_y_blocked: false,
            size: 0.1 * (fastrand::f32() * 0.5 + 0.5) * 2.0,
            u0: 0.0,
            u1: 0.0,
            v0: 0.0,
            v1: 0.0,
            color: [1.0; 3],
            alpha: 1.0,
            start: pos,
        }
    }

    /// The velocity of vanilla's 7-argument `Particle` constructor: `xa` plus
    /// up to 0.4 of jitter an axis, rescaled to a random speed, then 0.1 up.
    fn jittered_velocity(xa: DVec3) -> DVec3 {
        let jitter = || (fastrand::f64() * 2.0 - 1.0) * 0.4;
        let dir = xa + DVec3::new(jitter(), jitter(), jitter());
        let speed = (fastrand::f64() + fastrand::f64() + 1.0) * 0.15;
        let mut vel = dir / dir.length() * speed * 0.4;
        vel.y += 0.1;
        vel
    }

    /// Vanilla `FlameParticle` as `FlameParticle.Provider` makes it:
    /// `RisingParticle`'s constructor over the 7-argument `Particle` one,
    /// with the spawn velocity added to a hundredth of the jittered one.
    fn flame(pos: DVec3, velocity: DVec3, frame: &AtlasRegion) -> Self {
        let vel = Self::jittered_velocity(velocity) * 0.01 + velocity;
        let drift = || f64::from((fastrand::f32() - fastrand::f32()) * 0.05);
        let mut p = Self::base(Kind::Flame, pos, vel);
        p.box_pos = Some(pos);
        p.pos += DVec3::new(drift(), drift(), drift());
        p.friction = f64::from(0.96_f32);
        p.lifetime = (8.0 / (f64::from(fastrand::f32()) * 0.8 + 0.2)) as i32 + 4;
        p.set_sprite(frame);
        p
    }

    /// Vanilla `TerrainParticle` constructor chain: the 7-argument velocity,
    /// then the terrain gravity, halved quad size and random quarter sub-tile.
    fn terrain(pos: DVec3, velocity_arg: DVec3, region: AtlasRegion, color: [f32; 3]) -> Self {
        let mut p = Self::base(Kind::Terrain, pos, Self::jittered_velocity(velocity_arg));
        p.gravity = 1.0;
        p.size /= 2.0;
        p.color = color;
        // Random quarter sub-tile of the block sprite. The u0/u1 flip is
        // vanilla (`getU0` samples uo+1, `getU1` samples uo).
        let sprite_u = |f: f32| region.u_min + f * (region.u_max - region.u_min);
        let sprite_v = |f: f32| region.v_min + f * (region.v_max - region.v_min);
        let uo = fastrand::f32() * 3.0;
        let vo = fastrand::f32() * 3.0;
        p.u0 = sprite_u((uo + 1.0) / 4.0);
        p.u1 = sprite_u(uo / 4.0);
        p.v0 = sprite_v(vo / 4.0);
        p.v1 = sprite_v((vo + 1.0) / 4.0);
        p
    }

    /// Vanilla `EndRodParticle`: velocity taken verbatim from the spawn call
    /// (the 3-arg `Particle` constructor adds no jitter), tiny gravity, no
    /// collision, warm fade color.
    fn end_rod(pos: DVec3, vel: DVec3, frames: &[AtlasRegion; 8]) -> Self {
        let mut p = Self::base(Kind::EndRod, pos, vel);
        p.size *= 0.75;
        p.lifetime = 60 + fastrand::i32(0..12);
        p.gravity = f64::from(0.0125f32);
        p.friction = f64::from(0.91f32);
        p.set_sprite(&frames[0]);
        p
    }

    /// What the `BaseAshSmokeParticle` and `DustParticleBase` constructors
    /// share.
    fn ash(kind: Kind, pos: DVec3, vel: DVec3, frames: &[AtlasRegion; 8], scale: f32) -> Self {
        let mut p = Self::base(kind, pos, vel);
        p.friction = f64::from(0.96f32);
        p.speed_up_when_y_blocked = true;
        p.size *= 0.75 * scale;
        p.set_sprite(&frames[0]);
        p
    }

    /// Vanilla `SmokeParticle` as `SmokeParticle.Provider` makes it (scale
    /// 1, or 2.5 for `LargeSmokeParticle`): `BaseAshSmokeParticle` over the
    /// 7-argument `Particle`
    /// constructor, its velocity scaled to 10% plus the spawn velocity.
    fn smoke(pos: DVec3, velocity: DVec3, frames: &[AtlasRegion; 8], scale: f32) -> Self {
        let vel = Self::jittered_velocity(DVec3::ZERO) * 0.1 + velocity;
        let mut p = Self::ash(Kind::Smoke, pos, vel, frames, scale);
        p.gravity = f64::from(-0.1f32);
        let grey = fastrand::f32() * 0.3;
        p.color = [grey; 3];
        p.lifetime =
            ((8.0 / (f64::from(fastrand::f32()) * 0.8 + 0.2) * f64::from(scale)) as i32).max(1);
        p
    }

    /// Vanilla `ExplodeParticle` as `ExplodeParticle.Provider` makes it: the
    /// spawn velocity plus up to 0.05 of jitter per axis, a grey from 0.7 to 1,
    /// gravity -0.1, friction 0.9 and a lifetime of `16 / (0.2..1.0) + 2`.
    fn poof(pos: DVec3, velocity: DVec3, frames: &[AtlasRegion; 8]) -> Self {
        let jitter = || f64::from((fastrand::f32() * 2.0 - 1.0) * 0.05);
        let vel = velocity + DVec3::new(jitter(), jitter(), jitter());
        let mut p = Self::base(Kind::Poof, pos, vel);
        p.gravity = f64::from(-0.1f32);
        p.friction = f64::from(0.9f32);
        let grey = fastrand::f32() * 0.3 + 0.7;
        p.color = [grey; 3];
        p.size = 0.1 * (fastrand::f32() * fastrand::f32() * 6.0 + 1.0);
        p.lifetime = (16.0 / (f64::from(fastrand::f32()) * 0.8 + 0.2)) as i32 + 2;
        p.set_sprite(&frames[p.sprite_index(frames.len())]);
        p
    }

    /// Vanilla `CritParticle` as `CritParticle.Provider` makes it: 10% of the
    /// jittered velocity plus 40% of the spawn one, already a tick old.
    fn crit(pos: DVec3, velocity: DVec3, region: &AtlasRegion) -> Self {
        let vel = Self::jittered_velocity(DVec3::ZERO) * f64::from(0.1f32) + velocity * 0.4;
        let mut p = Self::base(Kind::Crit, pos, vel);
        p.friction = f64::from(0.7f32);
        p.gravity = 0.5;
        let grey = fastrand::f32() * 0.3 + 0.6;
        p.color = [grey; 3];
        p.size *= 0.75;
        p.lifetime = ((6.0 / (f64::from(fastrand::f32()) * 0.8 + 0.6)) as i32).max(1);
        p.set_sprite(region);
        p.tick_crit();
        p
    }

    /// Vanilla `CritParticle.tick`.
    fn tick_crit(&mut self) {
        self.age += 1;
        self.vel.y -= 0.04 * self.gravity;
        self.pos += self.vel;
        self.vel *= self.friction;
        self.color[1] *= 0.96;
        self.color[2] *= 0.9;
    }

    /// Vanilla `BubbleParticle`: the spawn velocity at 20% plus up to 0.02 of
    /// jitter an axis, and a lifetime of `8 / (0.2..1.0)`.
    fn bubble(pos: DVec3, velocity: DVec3, region: &AtlasRegion) -> Self {
        let mut p = Self::base(Kind::Bubble, pos, DVec3::ZERO);
        p.size *= fastrand::f32() * 0.6 + 0.2;
        let jitter = || f64::from((fastrand::f32() * 2.0 - 1.0) * 0.02);
        p.vel = velocity * f64::from(0.2f32) + DVec3::new(jitter(), jitter(), jitter());
        p.lifetime = (8.0 / (f64::from(fastrand::f32()) * 0.8 + 0.2)) as i32;
        p.set_sprite(region);
        p
    }

    /// Vanilla `BubbleParticle.tick`: false once it leaves water.
    fn tick_bubble(&mut self, chunks: &ChunkStore, block_state_table: BlockStateTable) -> bool {
        self.age += 1;
        self.vel.y += 0.002;
        self.move_with_collision(chunks, block_state_table);
        self.vel *= f64::from(0.85f32);
        let at = self.pos.floor().as_ivec3();
        let fluid = block_state_table
            .block_state_data(chunks.get_block_state(at.x, at.y, at.z))
            .fluid();
        fluid.kind == FluidKind::Water
    }

    /// Vanilla `GustParticle`: a quad of 1 (0.15 for the small one) that
    /// lives 12 to 15 ticks.
    fn gust(pos: DVec3, small: bool, frames: &[AtlasRegion]) -> Self {
        let kind = if small { Kind::SmallGust } else { Kind::Gust };
        let mut p = Self::base(kind, pos, DVec3::ZERO);
        p.lifetime = 12 + fastrand::i32(0..4);
        p.size = if small { GUST_SMALL_SCALE } else { 1.0 };
        p.set_sprite(&frames[0]);
        p
    }

    /// Vanilla `HugeExplosionParticle` as `HugeExplosionParticle.Provider`
    /// makes it: `size` is the spawn call's x argument, which sets the quad
    /// size to `2 * (1 - size * 0.5)`.
    fn explosion(pos: DVec3, size: f64, frames: &[AtlasRegion; 16]) -> Self {
        let mut p = Self::base(Kind::Explosion, pos, DVec3::ZERO);
        p.lifetime = 6 + fastrand::i32(0..4);
        let grey = fastrand::f32() * 0.6 + 0.4;
        p.color = [grey; 3];
        p.size = 2.0 * (1.0 - size as f32 * 0.5);
        p.set_sprite(&frames[0]);
        p
    }

    /// A particle that starts `offset` away from `pos`, where it flies to.
    fn flying_to(kind: Kind, pos: DVec3, offset: DVec3, region: &AtlasRegion) -> Self {
        let mut p = Self::base(kind, pos + offset, offset);
        p.start = pos;
        p.size = 0.1 * (fastrand::f32() * 0.5 + 0.2);
        p.set_sprite(region);
        p
    }

    /// Vanilla `NautilusProvider`.
    fn fly_towards(pos: DVec3, vel: DVec3, region: &AtlasRegion) -> Self {
        let mut p = Self::flying_to(Kind::FlyTowards, pos, vel, region);
        let brightness = fastrand::f32() * 0.6 + 0.4;
        p.color = [0.9 * brightness, 0.9 * brightness, brightness];
        p.lifetime = (fastrand::f32() * 10.0) as i32 + 30;
        p
    }

    /// `FlyTowardsPositionParticle.tick`'s position, `age` ticks in.
    fn fly_towards_pos(&self) -> DVec3 {
        let remaining = 1.0 - self.age as f32 / self.lifetime as f32;
        let mut sag = 1.0 - remaining;
        sag *= sag;
        sag *= sag;
        let mut at = self.start + self.vel * f64::from(remaining);
        at.y -= f64::from(sag * 1.2);
        at
    }

    /// Vanilla `OminousSpawnProvider`.
    fn fly_straight(pos: DVec3, vel: DVec3, region: &AtlasRegion) -> Self {
        let mut p = Self::flying_to(Kind::FlyStraight, pos, vel, region);
        p.size *= fastrand::f32() * 2.0 + 3.0;
        p.lifetime = (fastrand::f32() * 5.0) as i32 + 25;
        p
    }

    /// `FlyStraightTowardsParticle.tick`.
    fn tick_fly_straight(&mut self) {
        self.age += 1;
        let progress = self.age as f32 / self.lifetime as f32;
        self.pos = self.start + self.vel * f64::from(1.0 - progress);
        self.color = int_to_rgb(argb_lerp(
            progress,
            OMINOUS_SPAWN_START_COLOR,
            OMINOUS_SPAWN_END_COLOR,
        ));
    }

    /// Vanilla `DragonBreathParticle` as `DragonBreathParticle.Provider` makes
    /// it: the spawn velocity through `Particle.setPower`, a random purple and
    /// a lifetime of `20 / (0.2..1.0)`.
    fn dragon_breath(pos: DVec3, velocity: DVec3, power: f32, frames: &[AtlasRegion; 3]) -> Self {
        let lift = DVec3::Y * f64::from(0.1f32);
        let vel = (velocity - lift) * f64::from(power) + lift;
        let mut p = Self::base(Kind::DragonBreath, pos, vel);
        p.friction = f64::from(0.96f32);
        let between = |min: f32, max: f32| fastrand::f32() * (max - min) + min;
        p.color = [
            between(0.7176471, 0.8745098),
            0.0,
            between(0.8235294, 0.9764706),
        ];
        p.size *= 0.75;
        p.lifetime = (20.0 / (f64::from(fastrand::f32()) * 0.8 + 0.2)) as i32;
        p.set_sprite(&frames[0]);
        p
    }

    /// Vanilla `DustParticle` over `DustParticleBase`, `color` in RGB24. Unlike
    /// smoke, the spawn velocity is scaled down with the jitter.
    fn dust(
        pos: DVec3,
        velocity: DVec3,
        color: i32,
        scale: f32,
        frames: &[AtlasRegion; 8],
    ) -> Self {
        let scale = scale.clamp(0.01, 4.0);
        let vel = Self::jittered_velocity(velocity) * f64::from(0.1f32);
        let mut p = Self::ash(Kind::Dust, pos, vel, frames, scale);
        let base_lifetime = (8.0 / (fastrand::f64() * 0.8 + 0.2)) as i32;
        p.lifetime = (base_lifetime as f32 * scale).max(1.0) as i32;
        let factor = fastrand::f32() * 0.4 + 0.6;
        p.color = int_to_rgb(color).map(|c| (fastrand::f32() * 0.2 + 0.8) * c * factor);
        p
    }

    /// `DragonBreathParticle.tick`. Its ground branches never run: without
    /// physics nothing sets `onGround`.
    fn tick_dragon_breath(&mut self, frames: &[AtlasRegion; 3]) {
        self.age += 1;
        self.set_sprite(&frames[self.sprite_index(frames.len())]);
        self.pos += self.vel;
        self.speed_up_when_level();
        self.vel.x *= self.friction;
        self.vel.z *= self.friction;
    }

    /// The sideways push of a particle whose y didn't change this tick.
    fn speed_up_when_level(&mut self) {
        if self.pos.y == self.prev_pos.y {
            self.vel.x *= 1.1;
            self.vel.z *= 1.1;
        }
    }

    /// Vanilla `SpriteSet.get(age, lifetime)`: the frame `age` of `lifetime`
    /// falls on, out of `count`.
    fn sprite_index(&self, count: usize) -> usize {
        self.age as usize * (count - 1) / self.lifetime as usize
    }

    /// Vanilla `getQuadSize(partialTick)`.
    fn quad_size(&self, partial_tick: f32) -> f32 {
        match self.kind {
            Kind::Smoke | Kind::Crit | Kind::DragonBreath | Kind::Dust => {
                self.size
                    * ((self.age as f32 + partial_tick) / self.lifetime as f32 * 32.0)
                        .clamp(0.0, 1.0)
            }
            Kind::Flame => {
                let progress = (self.age as f32 + partial_tick) / self.lifetime as f32;
                self.size * (1.0 - progress * progress * 0.5)
            }
            Kind::Terrain
            | Kind::EndRod
            | Kind::Explosion
            | Kind::Poof
            | Kind::Bubble
            | Kind::Gust
            | Kind::SmallGust
            | Kind::FlyTowards
            | Kind::FlyStraight => self.size,
        }
    }

    /// Vanilla `getLightCoords`, read each frame at the current position.
    fn light(&self, world: &WorldLight) -> LightLevels {
        match self.kind {
            // `Particle.getLightCoords`: sky light alone outside loaded chunks.
            Kind::Terrain
            | Kind::Smoke
            | Kind::Poof
            | Kind::Flame
            | Kind::Crit
            | Kind::Bubble
            | Kind::DragonBreath
            | Kind::FlyTowards
            | Kind::FlyStraight
            | Kind::Dust => {
                let at = self.pos.floor().as_ivec3();
                let loaded = world
                    .chunks
                    .get_chunk(&ChunkPos::new(at.x.div_euclid(16), at.z.div_euclid(16)))
                    .is_some();
                if loaded {
                    block_lighter::light_coords(world, at.to_array())
                } else {
                    LightLevels::new(15, 0)
                }
            }
            // `SimpleAnimatedParticle`, `HugeExplosionParticle`'s and
            // `GustParticle`'s 15728880.
            Kind::EndRod | Kind::Explosion | Kind::Gust | Kind::SmallGust => {
                LightLevels::FULL_BRIGHT
            }
        }
    }

    /// `getLightCoords` as the shaders read it: a flame and a nautilus add
    /// block light as they age (`LightCoordsUtil.addSmoothBlockEmission`).
    fn light_lane(&self, world: &WorldLight, partial_tick: f32) -> f32 {
        let levels = self.light(world);
        let emission = match self.kind {
            Kind::Flame => (self.age as f32 + partial_tick) / self.lifetime as f32,
            Kind::FlyTowards => (self.age as f32 / self.lifetime as f32).powi(4),
            Kind::FlyStraight => 1.0,
            _ => return levels.lane(),
        };
        let emitted = (emission.clamp(0.0, 1.0) * SMOOTH_LIGHT_MAX).trunc();
        let block = (f32::from(levels.block()) * 16.0 + emitted).min(SMOOTH_LIGHT_MAX);
        levels.lane() - f32::from(levels.block()) * 16.0 + block
    }

    /// Vanilla `SingleQuadParticle.setSprite`.
    fn set_sprite(&mut self, frame: &AtlasRegion) {
        self.u0 = frame.u_min;
        self.u1 = frame.u_max;
        self.v0 = frame.v_min;
        self.v1 = frame.v_max;
    }

    /// Vanilla `BreakingItemParticle`: the base-constructor velocity (zero
    /// argument, jitter only) scaled to 10%, plus the spawn velocity. Shares
    /// the halved quad size and quarter sub-tile sampling with terrain.
    fn breaking_item(pos: DVec3, velocity: DVec3, region: AtlasRegion) -> Self {
        let mut p = Self::terrain(pos, DVec3::ZERO, region, [1.0; 3]);
        p.vel = p.vel * 0.1 + velocity;
        p
    }

    /// One particle of a thrown egg's or snowball's break.
    fn item_break(pos: DVec3, kind: ItemBreak, region: AtlasRegion) -> Self {
        match kind {
            ItemBreak::Item(spread) => {
                let jitter = || (f64::from(fastrand::f32()) - 0.5) * spread;
                Self::breaking_item(pos, dvec3(jitter(), jitter(), jitter()), region)
            }
            // `BreakingItemParticle`'s short constructor, without the 0.1.
            ItemBreak::Snowball => Self::terrain(pos, DVec3::ZERO, region, [1.0; 3]),
        }
    }

    /// Vanilla `Particle.tick`. Returns false when the particle expires.
    fn tick(
        &mut self,
        chunks: &ChunkStore,
        block_state_table: BlockStateTable,
        sprites: &ParticleSprites,
    ) -> bool {
        self.prev_pos = self.pos;
        if self.age >= self.lifetime {
            return false;
        }
        match self.kind {
            Kind::Bubble => return self.tick_bubble(chunks, block_state_table),
            Kind::Crit => {
                self.tick_crit();
                return true;
            }
            Kind::DragonBreath => {
                self.tick_dragon_breath(&sprites.dragon_breath);
                return true;
            }
            // `GustParticle.tick`.
            Kind::Gust => {
                self.age += 1;
                self.set_sprite(&sprites.gust[self.sprite_index(sprites.gust.len())]);
                return true;
            }
            Kind::SmallGust => {
                self.age += 1;
                self.set_sprite(&sprites.small_gust[self.sprite_index(sprites.small_gust.len())]);
                return true;
            }
            Kind::FlyTowards => {
                self.age += 1;
                self.pos = self.fly_towards_pos();
                return true;
            }
            Kind::FlyStraight => {
                self.tick_fly_straight();
                return true;
            }
            _ => {}
        }
        self.age += 1;
        self.vel.y -= 0.04 * self.gravity;
        match self.kind {
            Kind::Terrain | Kind::Smoke | Kind::Poof | Kind::Dust => {
                self.move_with_collision(chunks, block_state_table)
            }
            // EndRodParticle.move() and FlameParticle.move() skip collision
            // entirely.
            Kind::EndRod | Kind::Flame => {
                self.pos = self.box_pos.take().unwrap_or(self.pos) + self.vel;
            }
            // `HugeExplosionParticle.tick` never moves.
            Kind::Explosion
            | Kind::Crit
            | Kind::Bubble
            | Kind::DragonBreath
            | Kind::Gust
            | Kind::SmallGust
            | Kind::FlyTowards
            | Kind::FlyStraight => {}
        }
        if self.speed_up_when_y_blocked {
            self.speed_up_when_level();
        }
        self.vel *= self.friction;
        if self.on_ground {
            self.vel.x *= 0.7;
            self.vel.z *= 0.7;
        }
        match self.kind {
            Kind::Terrain
            | Kind::Flame
            | Kind::Crit
            | Kind::Bubble
            | Kind::DragonBreath
            | Kind::Gust
            | Kind::SmallGust
            | Kind::FlyTowards
            | Kind::FlyStraight => {}
            // `BaseAshSmokeParticle.tick`, `DustParticleBase.tick`:
            // `setSpriteFromAge`.
            Kind::Smoke | Kind::Poof | Kind::Dust => {
                self.set_sprite(&sprites.generic[self.sprite_index(sprites.generic.len())])
            }
            Kind::Explosion => {
                self.set_sprite(&sprites.explosion[self.sprite_index(sprites.explosion.len())])
            }
            // SimpleAnimatedParticle.tick: advance the sprite frame, then
            // after half-life fade alpha out and lerp toward the fade color.
            Kind::EndRod => {
                self.set_sprite(&sprites.end_rod[(self.age * 7 / self.lifetime) as usize]);
                if self.age > self.lifetime / 2 {
                    self.alpha = 1.0 - (self.age - self.lifetime / 2) as f32 / self.lifetime as f32;
                    for (c, f) in self.color.iter_mut().zip(END_ROD_FADE) {
                        *c += (f - *c) * 0.2;
                    }
                }
            }
        }
        true
    }

    /// Vanilla `Particle.move`.
    fn move_with_collision(&mut self, chunks: &ChunkStore, block_state_table: BlockStateTable) {
        if self.stopped_by_collision {
            return;
        }
        let orig = self.vel;
        let mut delta = orig;
        if delta != DVec3::ZERO && delta.length_squared() < MAX_COLLISION_VELOCITY_SQ {
            let half = self.kind.half_width();
            let aabb = Aabb::from_center(self.pos, half, half);
            (delta, _) = resolve_collision(
                crate::physics::collision::CollisionWorld::new(chunks, block_state_table),
                aabb,
                orig.into(),
                0.0,
                false,
                &CollisionContext::position(self.pos.y),
            );
        }
        self.pos += delta;
        if orig.y.abs() >= 1e-5 && delta.y.abs() < 1e-5 {
            self.stopped_by_collision = true;
        }
        self.on_ground = orig.y != delta.y && orig.y < 0.0;
        if orig.x != delta.x {
            self.vel.x = 0.0;
        }
        if orig.z != delta.z {
            self.vel.z = 0.0;
        }
    }
}

/// The brightest smooth light coordinate of one channel.
const SMOOTH_LIGHT_MAX: f32 = 240.0;

/// `SimpleAnimatedParticle.setFadeColor(0xF2DEC9)` in `EndRodParticle`.
const END_ROD_FADE: [f32; 3] = [242.0 / 255.0, 222.0 / 255.0, 201.0 / 255.0];

/// Frame order from `assets/minecraft/particles/end_rod.json`: frame 0 is
/// `glitter_7` and the animation walks toward `glitter_0`.
pub const END_ROD_SPRITES: [&str; 8] = [
    "particle/glitter_7",
    "particle/glitter_6",
    "particle/glitter_5",
    "particle/glitter_4",
    "particle/glitter_3",
    "particle/glitter_2",
    "particle/glitter_1",
    "particle/glitter_0",
];

/// Frame order from `assets/minecraft/particles/smoke.json` and `poof.json`:
/// frame 0 is `generic_7` and the animation walks toward `generic_0`.
pub const GENERIC_SPRITES: [&str; 8] = [
    "particle/generic_7",
    "particle/generic_6",
    "particle/generic_5",
    "particle/generic_4",
    "particle/generic_3",
    "particle/generic_2",
    "particle/generic_1",
    "particle/generic_0",
];

/// Frame order from `assets/minecraft/particles/explosion.json`.
/// `assets/minecraft/particles/bubble.json`.
pub const BUBBLE_SPRITE: &str = "particle/bubble";

/// Frame order from `assets/minecraft/particles/dragon_breath.json`.
pub const DRAGON_BREATH_SPRITES: [&str; 3] = [
    "particle/generic_5",
    "particle/generic_6",
    "particle/generic_7",
];

/// Frame order from `assets/minecraft/particles/gust.json`.
pub const GUST_SPRITES: [&str; 12] = [
    "particle/gust_0",
    "particle/gust_1",
    "particle/gust_2",
    "particle/gust_3",
    "particle/gust_4",
    "particle/gust_5",
    "particle/gust_6",
    "particle/gust_7",
    "particle/gust_8",
    "particle/gust_9",
    "particle/gust_10",
    "particle/gust_11",
];

/// Frame order from `assets/minecraft/particles/small_gust.json`.
pub const SMALL_GUST_SPRITES: [&str; 7] = [
    "particle/small_gust_0",
    "particle/small_gust_1",
    "particle/small_gust_2",
    "particle/small_gust_3",
    "particle/small_gust_4",
    "particle/small_gust_5",
    "particle/small_gust_6",
];

pub const EXPLOSION_SPRITES: [&str; 16] = [
    "particle/explosion_0",
    "particle/explosion_1",
    "particle/explosion_2",
    "particle/explosion_3",
    "particle/explosion_4",
    "particle/explosion_5",
    "particle/explosion_6",
    "particle/explosion_7",
    "particle/explosion_8",
    "particle/explosion_9",
    "particle/explosion_10",
    "particle/explosion_11",
    "particle/explosion_12",
    "particle/explosion_13",
    "particle/explosion_14",
    "particle/explosion_15",
];

/// `assets/minecraft/particles/nautilus.json`'s only sprite.
pub const NAUTILUS_SPRITE: &str = "particle/nautilus";

/// `assets/minecraft/particles/flame.json`'s only texture.
pub const FLAME_SPRITE: &str = "particle/flame";

/// `assets/minecraft/particles/crit.json`'s only texture.
pub const CRIT_SPRITE: &str = "particle/critical_hit";

/// `assets/minecraft/particles/soul_fire_flame.json`'s only texture.
pub const SOUL_FIRE_FLAME_SPRITE: &str = "particle/soul_fire_flame";

/// `assets/minecraft/particles/ominous_spawning.json`'s only texture.
pub const OMINOUS_SPAWNING_SPRITE: &str = "particle/ominous_spawning";

/// `OminousSpawnProvider`'s colors.
const OMINOUS_SPAWN_START_COLOR: i32 = -12210434;
const OMINOUS_SPAWN_END_COLOR: i32 = -1;

/// Every sprite a particle animation samples, for the atlas to pack: a set
/// missing here draws as nothing.
pub fn atlas_sprites<'a>() -> impl Iterator<Item = &'a str> {
    [
        END_ROD_SPRITES.as_slice(),
        &GENERIC_SPRITES,
        &EXPLOSION_SPRITES,
        &[NAUTILUS_SPRITE],
        &[FLAME_SPRITE],
        &[SOUL_FIRE_FLAME_SPRITE],
        &[OMINOUS_SPAWNING_SPRITE],
        &[CRIT_SPRITE],
        &[BUBBLE_SPRITE],
        &DRAGON_BREATH_SPRITES,
        &GUST_SPRITES,
        &SMALL_GUST_SPRITES,
    ]
    .into_iter()
    .flatten()
    .copied()
}

/// The frames of each sprite set the particle kinds sample.
#[derive(Clone, Copy)]
struct ParticleSprites {
    end_rod: [AtlasRegion; 8],
    /// `smoke`, `poof` and `dust`.
    generic: [AtlasRegion; 8],
    explosion: [AtlasRegion; 16],
    nautilus: AtlasRegion,
    flame: AtlasRegion,
    soul_fire_flame: AtlasRegion,
    ominous_spawning: AtlasRegion,
    crit: AtlasRegion,
    bubble: AtlasRegion,
    dragon_breath: [AtlasRegion; 3],
    gust: [AtlasRegion; 12],
    small_gust: [AtlasRegion; 7],
}

/// Vanilla `WeightedRandom.getTotalWeight`.
fn total_weight<T>(items: &[T], weight: impl Fn(&T) -> i32) -> i64 {
    items.iter().map(|item| i64::from(weight(item))).sum()
}

/// Vanilla `WeightedRandom.getRandomItem`: an item picked with a chance
/// proportional to its weight out of `total`, `None` when that is nothing.
fn weighted_pick<T>(items: &[T], total: i64, weight: impl Fn(&T) -> i32) -> Option<&T> {
    if total <= 0 {
        return None;
    }
    let mut pick = fastrand::i64(0..total);
    items.iter().find(|item| {
        pick -= i64::from(weight(item));
        pick < 0
    })
}

/// `ClientExplosionTracker.MAX_PARTICLES_PER_TICK`.
const MAX_EXPLOSION_PARTICLES_PER_TICK: i64 = 512;

/// One entry of a `ClientboundExplodePacket`'s block particles, an
/// `ExplosionParticleInfo` with its weight. `kind` is `None` for a particle
/// pomme draws nothing for.
#[derive(Clone, Debug)]
pub struct ExplosionBlockParticle {
    pub kind: Option<ServerParticleKind>,
    pub scaling: f32,
    pub speed: f32,
    pub weight: i32,
}

/// `ClientExplosionTracker.ExplosionInfo`.
#[derive(Clone, Debug)]
pub struct TrackedExplosion {
    pub center: DVec3,
    pub radius: f32,
    pub block_count: i32,
    pub particles: Vec<ExplosionBlockParticle>,
}

impl TrackedExplosion {
    /// Vanilla `ClientExplosionTracker.addParticle`: a point in the blast
    /// sphere, uniform by volume, that must be in air; the particle is one of
    /// the weighted list, placed `scaling` of the way out and flying outward
    /// faster the nearer the center it started. `None` when the point isn't
    /// air or the weights add up to nothing.
    fn roll_particle(
        &self,
        is_air: impl FnOnce(DVec3) -> bool,
    ) -> Option<(Option<ServerParticleKind>, DVec3, DVec3)> {
        let unit = || f64::from(fastrand::f32() * 2.0 - 1.0);
        let dir = DVec3::new(unit(), unit(), unit()).normalize_or_zero();
        let dist = (f64::from(fastrand::f32()).cbrt() as f32) * self.radius;
        let offset = dir * f64::from(dist);
        if !is_air(self.center + offset) {
            return None;
        }
        let speed = 0.5 / (dist / self.radius + 0.1) * fastrand::f32() * fastrand::f32() + 0.3;
        let weight = |p: &ExplosionBlockParticle| p.weight;
        let info = weighted_pick(
            &self.particles,
            total_weight(&self.particles, weight),
            weight,
        )?;
        Some((
            info.kind,
            self.center + offset * f64::from(info.scaling),
            dir * f64::from(speed * info.speed),
        ))
    }
}

/// Vanilla `HugeExplosionSeedParticle`: draws nothing, and for its 8 ticks
/// scatters 6 explosion particles a tick across a 4-block spread.
struct ExplosionEmitter {
    pos: DVec3,
    age: i32,
}

impl ExplosionEmitter {
    const LIFETIME: i32 = 8;

    /// One tick: hands each of the 6 spawns' position and size to `spawn`.
    /// False once the emitter is spent.
    fn tick(&mut self, mut spawn: impl FnMut(DVec3, f64)) -> bool {
        let size = f64::from(self.age as f32 / Self::LIFETIME as f32);
        for _ in 0..6 {
            let offset = || (fastrand::f64() - fastrand::f64()) * 4.0;
            spawn(self.pos + DVec3::new(offset(), offset(), offset()), size);
        }
        self.age += 1;
        self.age != Self::LIFETIME
    }
}

/// A `GustSeedParticle.Provider`'s arguments.
#[derive(Clone, Copy)]
struct GustEmitterKind {
    scale: f64,
    lifetime: i32,
    tick_delay_in_between: i32,
}

/// `ParticleResources`: `GUST_EMITTER_LARGE` and `GUST_EMITTER_SMALL`.
const GUST_EMITTER_LARGE: GustEmitterKind = GustEmitterKind {
    scale: 3.0,
    lifetime: 7,
    tick_delay_in_between: 0,
};
const GUST_EMITTER_SMALL: GustEmitterKind = GustEmitterKind {
    scale: 1.0,
    lifetime: 3,
    tick_delay_in_between: 2,
};

/// Vanilla `GustSeedParticle`: draws nothing, and every
/// `tickDelayInBetween + 1` ticks scatters 3 gusts across a spread of
/// `scale`.
struct GustEmitter {
    pos: DVec3,
    age: i32,
    kind: GustEmitterKind,
}

impl GustEmitter {
    fn new(pos: DVec3, kind: GustEmitterKind) -> Self {
        Self { pos, age: 0, kind }
    }

    /// One tick: hands each spawn's position to `spawn`. False once the
    /// emitter is spent.
    fn tick(&mut self, mut spawn: impl FnMut(DVec3)) -> bool {
        if self.age % (self.kind.tick_delay_in_between + 1) == 0 {
            for _ in 0..3 {
                let offset = || (fastrand::f64() - fastrand::f64()) * self.kind.scale;
                spawn(self.pos + DVec3::new(offset(), offset(), offset()));
            }
        }
        let spent = self.age == self.kind.lifetime;
        self.age += 1;
        !spent
    }
}

/// `LargeSmokeParticle`'s scale over `SmokeParticle.Provider`'s.
const LARGE_SMOKE_SCALE: f32 = 2.5;

/// Server-sent particle types pomme implements. `from_id` returning `None`
/// drops the packet in the network handler, before the event channel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ServerParticleKind {
    EndRod,
    /// `ParticleTypes.POOF`.
    Poof,
    /// `ParticleTypes.SMOKE`.
    Smoke,
    /// `ParticleTypes.LARGE_SMOKE`.
    LargeSmoke,
    /// `ParticleTypes.FLAME`.
    Flame,
    /// `ParticleTypes.SOUL_FIRE_FLAME`.
    SoulFireFlame,
    /// `ParticleTypes.OMINOUS_SPAWNING`: its speed is the offset it flies in
    /// from.
    OminousSpawning,
    /// `ParticleTypes.CRIT`.
    Crit,
    /// `ParticleTypes.EXPLOSION`: its x speed is the particle's size.
    Explosion,
    /// `ParticleTypes.EXPLOSION_EMITTER`.
    ExplosionEmitter,
    /// `ParticleTypes.NAUTILUS`: its speed is the offset it flies in from.
    Nautilus,
    /// `ParticleTypes.BUBBLE`.
    Bubble,
    /// `ParticleTypes.DRAGON_BREATH`, with its `PowerParticleOption.power`.
    DragonBreath(f32),
    /// `ParticleTypes.DUST`, with its `DustParticleOptions`.
    Dust {
        color: i32,
        scale: f32,
    },
    /// `ParticleTypes.GUST`.
    Gust,
    /// `ParticleTypes.SMALL_GUST`.
    SmallGust,
    /// `ParticleTypes.GUST_EMITTER_LARGE`.
    GustEmitterLarge,
    /// `ParticleTypes.GUST_EMITTER_SMALL`.
    GustEmitterSmall,
}

impl ServerParticleKind {
    /// `DustParticleOptions.REDSTONE`.
    pub(crate) const REDSTONE: Self = Self::redstone_dust(1.0);

    pub(crate) const fn redstone_dust(scale: f32) -> Self {
        Self::Dust {
            color: 0x00FF_0000,
            scale,
        }
    }

    /// Maps a particle registry id (`ParticleTypes` registration order in the
    /// 26.3 reference; ids shift between versions), with default options.
    pub fn from_id(id: u32) -> Option<Self> {
        match id {
            3 => Some(Self::Bubble),
            13 => Some(Self::Crit),
            15 => Some(Self::DragonBreath(1.0)),
            21 => Some(Self::REDSTONE),
            27 => Some(Self::EndRod),
            29 => Some(Self::ExplosionEmitter),
            30 => Some(Self::Explosion),
            31 => Some(Self::Gust),
            32 => Some(Self::SmallGust),
            33 => Some(Self::GustEmitterLarge),
            34 => Some(Self::GustEmitterSmall),
            65 => Some(Self::LargeSmoke),
            69 => Some(Self::Poof),
            39 => Some(Self::Flame),
            50 => Some(Self::SoulFireFlame),
            122 => Some(Self::OminousSpawning),
            72 => Some(Self::Smoke),
            85 => Some(Self::Nautilus),
            _ => None,
        }
    }

    /// Vanilla `ParticleType.getOverrideLimiter`.
    fn override_limiter(self) -> bool {
        match self {
            Self::EndRod
            | Self::Smoke
            | Self::LargeSmoke
            | Self::Flame
            | Self::SoulFireFlame
            | Self::Crit
            | Self::Bubble
            | Self::DragonBreath(_)
            | Self::Dust { .. }
            | Self::SmallGust
            | Self::Nautilus => false,
            Self::OminousSpawning => true,
            // `ParticleTypes.register("gust", true)`.
            Self::Gust | Self::GustEmitterLarge | Self::GustEmitterSmall => true,
            // `ParticleTypes.register("poof", true)`.
            Self::Poof => true,
            // `ParticleTypes.register("explosion", true)`.
            Self::Explosion | Self::ExplosionEmitter => true,
        }
    }
}

/// The sprite an item particle of `kind` draws.
// TODO: vanilla picks the sprite from the stack's item model
// (`BreakingItemParticle.ItemParticleProvider.getSprite`).
pub fn item_particle_texture(kind: pomme_registry::builtin::ItemKind) -> String {
    format!(
        "item/{}",
        crate::player::inventory::item_resource_name(kind)
    )
}

/// `ThrownEgg.handleEntityEvent`'s per-axis velocity range.
pub const EGG_BREAK_SPREAD: f64 = 0.08;

/// What a thrown egg's or snowball's break (`handleEntityEvent(3)`) spawns.
#[derive(Clone, Copy, Debug)]
pub enum ItemBreak {
    /// `ParticleTypes.ITEM`, with up to this much random velocity per axis.
    Item(f64),
    /// `ParticleTypes.ITEM_SNOWBALL`, for a snowball without an item.
    Snowball,
}

pub struct ParticleStore {
    particles: Vec<Particle>,
    /// Spawned this tick; drained after live particles tick, so a particle's
    /// first physics tick is the tick after it spawns (vanilla
    /// `ParticleEngine.particlesToAdd`).
    pending: Vec<Particle>,
    uv_map: AtlasUVMap,
    sprites: ParticleSprites,
    emitters: Vec<ExplosionEmitter>,
    gust_emitters: Vec<GustEmitter>,
    pending_gust_emitters: Vec<GustEmitter>,
    /// Emitters spawned this tick, which first tick on the next, like
    /// [`Self::pending`].
    pending_emitters: Vec<ExplosionEmitter>,
    explosions: Vec<TrackedExplosion>,
    grass_colormap: Arc<Colormap>,
    foliage_colormap: Arc<Colormap>,
    dry_foliage_colormap: Arc<Colormap>,
}

impl ParticleStore {
    pub fn new(
        uv_map: AtlasUVMap,
        grass_colormap: Arc<Colormap>,
        foliage_colormap: Arc<Colormap>,
        dry_foliage_colormap: Arc<Colormap>,
    ) -> Self {
        let sprites = ParticleSprites {
            end_rod: END_ROD_SPRITES.map(|k| uv_map.get_region(k)),
            generic: GENERIC_SPRITES.map(|k| uv_map.get_region(k)),
            explosion: EXPLOSION_SPRITES.map(|k| uv_map.get_region(k)),
            nautilus: uv_map.get_region(NAUTILUS_SPRITE),
            flame: uv_map.get_region(FLAME_SPRITE),
            soul_fire_flame: uv_map.get_region(SOUL_FIRE_FLAME_SPRITE),
            ominous_spawning: uv_map.get_region(OMINOUS_SPAWNING_SPRITE),
            crit: uv_map.get_region(CRIT_SPRITE),
            bubble: uv_map.get_region(BUBBLE_SPRITE),
            dragon_breath: DRAGON_BREATH_SPRITES.map(|k| uv_map.get_region(k)),
            gust: GUST_SPRITES.map(|k| uv_map.get_region(k)),
            small_gust: SMALL_GUST_SPRITES.map(|k| uv_map.get_region(k)),
        };
        Self {
            particles: Vec::new(),
            pending: Vec::new(),
            uv_map,
            sprites,
            emitters: Vec::new(),
            pending_emitters: Vec::new(),
            gust_emitters: Vec::new(),
            pending_gust_emitters: Vec::new(),
            explosions: Vec::new(),
            grass_colormap,
            foliage_colormap,
            dry_foliage_colormap,
        }
    }

    /// Vanilla `ClientLevel.addDestroyBlockEffect`: a grid of terrain
    /// particles across each box of the block's shape (4x4x4 for a full
    /// cube).
    pub fn add_destroy_block_effect(
        &mut self,
        pos: BlockPos,
        state: BlockState,
        registry: BlockRenderView<'_>,
        chunks: &ChunkStore,
        biome_climate: &HashMap<u32, BiomeClimate>,
    ) {
        let Some((region, color)) =
            self.terrain_appearance(pos, state, registry, chunks, biome_climate)
        else {
            return;
        };
        let block_state_data = registry.block_state_table().block_state_data(state);
        // Vanilla `ParticleEngine.destroy` scatters over the outline shape's
        // boxes, so a block with an empty outline emits nothing.
        let boxes: &[LocalBox] = block_shape::outline_shape(block_state_data);
        let shape_origin = block_state_data.outline_shape_position(pos.x, pos.y, pos.z);

        for b in boxes {
            let width_x = (b[3] - b[0]).min(1.0);
            let width_y = (b[4] - b[1]).min(1.0);
            let width_z = (b[5] - b[2]).min(1.0);
            let count_x = ((width_x / 0.25).ceil() as i32).max(2);
            let count_y = ((width_y / 0.25).ceil() as i32).max(2);
            let count_z = ((width_z / 0.25).ceil() as i32).max(2);
            for xx in 0..count_x {
                for yy in 0..count_y {
                    for zz in 0..count_z {
                        let rel_x = (xx as f64 + 0.5) / count_x as f64;
                        let rel_y = (yy as f64 + 0.5) / count_y as f64;
                        let rel_z = (zz as f64 + 0.5) / count_z as f64;
                        let spawn = DVec3::new(
                            shape_origin.x + rel_x * width_x + b[0],
                            shape_origin.y + rel_y * width_y + b[1],
                            shape_origin.z + rel_z * width_z + b[2],
                        );
                        self.push(Particle::terrain(
                            spawn,
                            DVec3::new(rel_x - 0.5, rel_y - 0.5, rel_z - 0.5),
                            region,
                            color,
                        ));
                    }
                }
            }
        }
    }

    /// Vanilla `ClientLevel.addParticle` of a `minecraft:block` particle
    /// (`TerrainParticle.Provider`) with zero speed, tinted at the block
    /// containing `pos`.
    pub fn add_block_particle(
        &mut self,
        pos: DVec3,
        state: BlockState,
        registry: BlockRenderView<'_>,
        chunks: &ChunkStore,
        biome_climate: &HashMap<u32, BiomeClimate>,
        camera_pos: DVec3,
    ) {
        if beyond_particle_range(camera_pos, pos)
            || registry.block_state_table().block_state_data(state).id() == "moving_piston"
        {
            return;
        }
        if let Some((region, color)) = self.terrain_appearance(
            BlockPos::containing(pos),
            state,
            registry,
            chunks,
            biome_climate,
        ) {
            self.push(Particle::terrain(pos, DVec3::ZERO, region, color));
        }
    }

    /// `TerrainParticle`'s sprite and color for `state` at `pos`; `None` for
    /// blocks that spawn no terrain particles.
    fn terrain_appearance(
        &self,
        pos: BlockPos,
        state: BlockState,
        registry: BlockRenderView<'_>,
        chunks: &ChunkStore,
        biome_climate: &HashMap<u32, BiomeClimate>,
    ) -> Option<(AtlasRegion, [f32; 3])> {
        let block_state_data = registry.block_state_table().block_state_data(state);
        if block_state_data.is_air() {
            return None;
        }
        let block_id = block_state_data.id();
        // The only vanilla `noTerrainParticles` blocks.
        if matches!(block_id, "barrier" | "structure_void") {
            return None;
        }

        // TerrainParticle base grey, multiplied by the block's biome tint.
        // grass_block is exempt (vanilla `colorAsTerrainParticle` returns
        // white for it — its particle texture is dirt).
        let mut color = [0.6f32; 3];
        let faces = registry.get_textures(state);
        if let Some(faces) = faces
            && faces.tint != Tint::None
            && block_id != "grass_block"
        {
            let tint = match faces.tint {
                Tint::Redstone => block_state_data.redstone_wire_rgb(),
                Tint::Stem => block_state_data.stem_rgb(),
                Tint::Constant(color) => int_to_rgb(color as i32),
                _ => self.blend_tint(
                    faces.tint,
                    state,
                    pos,
                    chunks,
                    biome_climate,
                    registry.block_state_table(),
                ),
            };
            for (c, t) in color.iter_mut().zip(tint) {
                *c *= t;
            }
        }

        let region = match faces {
            Some(faces) => self
                .uv_map
                .get_region(faces.particle.as_deref().unwrap_or(&faces.top)),
            // No face textures at all: the missing-texture region.
            None => self.uv_map.get_region(""),
        };
        Some((region, color))
    }

    /// `texture`'s atlas region, if the atlas has it.
    fn item_region(&self, texture: &str) -> Option<AtlasRegion> {
        self.uv_map
            .has_region(texture)
            .then(|| self.uv_map.get_region(texture))
    }

    /// Vanilla `LivingEntity.spawnItemParticles`: item crumbs thrown from the
    /// mouth along the look direction while eating.
    pub fn add_item_use_particles(
        &mut self,
        count: u32,
        texture: &str,
        eye_pos: DVec3,
        x_rot_deg: f32,
        y_rot_deg: f32,
    ) {
        let Some(region) = self.item_region(texture) else {
            return;
        };
        let x_rot = -(x_rot_deg as f64).to_radians();
        let y_rot = -(y_rot_deg as f64).to_radians();
        for _ in 0..count {
            let p = dvec3(
                (fastrand::f64() - 0.5) * 0.3,
                -fastrand::f64() * 0.6 - 0.3,
                0.6,
            );
            let p = util::y_rot(rot_x(p, x_rot), y_rot) + eye_pos;
            self.push(Particle::breaking_item(
                p,
                crumb_velocity(x_rot, y_rot),
                region,
            ));
        }
    }

    /// Vanilla `handleEntityEvent(3)` on a `ThrownEgg` or `Snowball`: eight
    /// particles of `texture` at the projectile.
    pub fn add_thrown_item_break_particles(
        &mut self,
        texture: &str,
        pos: DVec3,
        kind: ItemBreak,
        camera_pos: DVec3,
    ) {
        let Some(region) = self.item_region(texture) else {
            return;
        };
        if beyond_particle_range(camera_pos, pos) {
            return;
        }
        for _ in 0..8 {
            self.push(Particle::item_break(pos, kind, region));
        }
    }

    /// Vanilla `Fox.handleEntityEvent(45)`: eight crumbs of the food in its
    /// mouth, half its look vector ahead of its feet.
    pub fn add_fox_eating_particles(
        &mut self,
        texture: &str,
        pos: DVec3,
        look: crate::entity::components::LookDirection,
        camera_pos: DVec3,
    ) {
        let Some(region) = self.item_region(texture) else {
            return;
        };
        let x_rot = -f64::from(look.x_rot_rad());
        let y_rot = -f64::from(look.y_rot_rad());
        let ahead = look.as_vec().as_dvec3() / 2.0;
        let p = dvec3(pos.x + ahead.x, pos.y, pos.z + ahead.z);
        if beyond_particle_range(camera_pos, p) {
            return;
        }
        for _ in 0..8 {
            self.push(Particle::breaking_item(
                p,
                crumb_velocity(x_rot, y_rot),
                region,
            ));
        }
    }

    /// Vanilla `Panda.addEatingParticles`: six crumbs of the held item in
    /// front of the head. `ClientLevel.addParticle` culls each past 32 blocks.
    #[allow(clippy::too_many_arguments)]
    pub fn add_panda_eating_particles(
        &mut self,
        texture: &str,
        pos: DVec3,
        eye_y: f64,
        x_rot_deg: f32,
        y_rot_deg: f32,
        body_y_rot_deg: f32,
        camera_pos: DVec3,
    ) {
        let Some(region) = self.item_region(texture) else {
            return;
        };
        let rand = || f64::from(fastrand::f32());
        let x_rot = f64::from(-x_rot_deg.to_radians());
        let y_rot = f64::from(-y_rot_deg.to_radians());
        let body_rot = f64::from(-body_y_rot_deg.to_radians());
        for _ in 0..6 {
            let v = dvec3(
                (rand() - 0.5) * 0.1,
                rand() * 0.1 + 0.1,
                (rand() - 0.5) * 0.1,
            );
            let v = util::y_rot(rot_x(v, x_rot), y_rot);
            let p = dvec3(
                (rand() - 0.5) * 0.8,
                -rand() * 0.6 - 0.3,
                1.0 + (rand() - 0.5) * 0.4,
            );
            let p = util::y_rot(p, body_rot) + dvec3(pos.x, eye_y + 1.0, pos.z);
            if beyond_particle_range(camera_pos, p) {
                continue;
            }
            self.push(Particle::breaking_item(
                p,
                dvec3(v.x, v.y + 0.05, v.z),
                region,
            ));
        }
    }

    /// Vanilla `ClientPacketListener.handleParticleEvent`: count 0 is a
    /// single directional particle (velocity = dist * max_speed), otherwise a
    /// gaussian scatter of `count` particles around the position.
    #[allow(clippy::too_many_arguments)]
    pub fn add_particles_from_packet(
        &mut self,
        kind: ServerParticleKind,
        override_limiter: bool,
        pos: DVec3,
        dist: DVec3,
        max_speed: f64,
        count: u32,
        camera_pos: DVec3,
    ) {
        if count == 0 {
            self.add_server_particle(kind, override_limiter, pos, dist * max_speed, camera_pos);
            return;
        }
        for _ in 0..count {
            let scatter = dvec3(
                next_gaussian() * dist.x,
                next_gaussian() * dist.y,
                next_gaussian() * dist.z,
            );
            let vel = dvec3(next_gaussian(), next_gaussian(), next_gaussian()) * max_speed;
            self.add_server_particle(kind, override_limiter, pos + scatter, vel, camera_pos);
        }
    }

    /// `BaseSpawner.clientTick`'s pair of smoke and flame at `pos`.
    pub fn add_spawner_particles(&mut self, pos: DVec3, camera_pos: DVec3) {
        self.add_smoke_and(ServerParticleKind::Flame, pos, camera_pos);
    }

    pub fn add_smoke_and(&mut self, flame: ServerParticleKind, pos: DVec3, camera_pos: DVec3) {
        for kind in [ServerParticleKind::Smoke, flame] {
            self.add_server_particle(kind, false, pos, DVec3::ZERO, camera_pos);
        }
    }

    /// Vanilla `ClientLevel.doAddParticle`. Pomme reports
    /// `ParticleStatus::All` in client information, so the MINIMAL/DECREASED
    /// branches are unreachable and only the 32-block camera cull applies.
    pub fn add_server_particle(
        &mut self,
        kind: ServerParticleKind,
        override_limiter: bool,
        pos: DVec3,
        vel: DVec3,
        camera_pos: DVec3,
    ) {
        if !(override_limiter || kind.override_limiter()) && beyond_particle_range(camera_pos, pos)
        {
            return;
        }
        match kind {
            ServerParticleKind::EndRod => {
                self.push(Particle::end_rod(pos, vel, &self.sprites.end_rod))
            }
            ServerParticleKind::Poof => self.push(Particle::poof(pos, vel, &self.sprites.generic)),
            ServerParticleKind::Smoke => {
                self.push(Particle::smoke(pos, vel, &self.sprites.generic, 1.0))
            }
            ServerParticleKind::LargeSmoke => self.push(Particle::smoke(
                pos,
                vel,
                &self.sprites.generic,
                LARGE_SMOKE_SCALE,
            )),
            ServerParticleKind::Flame => self.push(Particle::flame(pos, vel, &self.sprites.flame)),
            ServerParticleKind::SoulFireFlame => {
                self.push(Particle::flame(pos, vel, &self.sprites.soul_fire_flame))
            }
            ServerParticleKind::OminousSpawning => self.push(Particle::fly_straight(
                pos,
                vel,
                &self.sprites.ominous_spawning,
            )),
            ServerParticleKind::Crit => self.push(Particle::crit(pos, vel, &self.sprites.crit)),
            ServerParticleKind::Gust => self.push(Particle::gust(pos, false, &self.sprites.gust)),
            ServerParticleKind::SmallGust => {
                self.push(Particle::gust(pos, true, &self.sprites.small_gust))
            }
            ServerParticleKind::GustEmitterLarge => self
                .pending_gust_emitters
                .push(GustEmitter::new(pos, GUST_EMITTER_LARGE)),
            ServerParticleKind::GustEmitterSmall => self
                .pending_gust_emitters
                .push(GustEmitter::new(pos, GUST_EMITTER_SMALL)),
            ServerParticleKind::Bubble => {
                self.push(Particle::bubble(pos, vel, &self.sprites.bubble))
            }
            ServerParticleKind::Dust { color, scale } => self.push(Particle::dust(
                pos,
                vel,
                color,
                scale,
                &self.sprites.generic,
            )),
            ServerParticleKind::DragonBreath(power) => self.push(Particle::dragon_breath(
                pos,
                vel,
                power,
                &self.sprites.dragon_breath,
            )),
            ServerParticleKind::Nautilus => {
                self.push(Particle::fly_towards(pos, vel, &self.sprites.nautilus))
            }
            ServerParticleKind::Explosion => {
                self.push(Particle::explosion(pos, vel.x, &self.sprites.explosion))
            }
            ServerParticleKind::ExplosionEmitter => {
                self.pending_emitters.push(ExplosionEmitter { pos, age: 0 })
            }
        }
    }

    /// The block's biome tint using vanilla's default blend radius.
    fn blend_tint(
        &self,
        tint: Tint,
        state: BlockState,
        pos: BlockPos,
        chunks: &ChunkStore,
        biome_climate: &HashMap<u32, BiomeClimate>,
        block_state_table: BlockStateTable,
    ) -> [f32; 3] {
        let sample_y = tint_sample_y(tint, state, pos.y, block_state_table);
        blend_color(pos.x, pos.z, |x, z| {
            let climate = biome_climate
                .get(&chunks.biome_id(x, sample_y, z))
                .copied()
                .unwrap_or_default();
            match tint {
                Tint::Grass | Tint::DoubleGrass => {
                    grass_color(&climate, &self.grass_colormap, x, z)
                }
                Tint::Foliage => foliage_color(&climate, &self.foliage_colormap),
                Tint::DryFoliage => dry_foliage_color(&climate, &self.dry_foliage_colormap),
                Tint::Water => climate.water_color,
                // State/fixed colors are resolved by the caller.
                Tint::None | Tint::Constant(_) | Tint::Redstone | Tint::Stem => [1.0; 3],
            }
        })
    }

    /// Vanilla `ParticleGroup` caps: hard limit plus probabilistic rejection
    /// once the reservoir fills.
    fn push(&mut self, particle: Particle) {
        let count = self.particles.len() + self.pending.len();
        if count >= MAX_PARTICLES {
            return;
        }
        if count >= RESERVOIR_START {
            let free = (MAX_PARTICLES - count) as f32 / 4096.0;
            if fastrand::f32() >= free * free {
                return;
            }
        }
        self.pending.push(particle);
    }

    pub fn clear(&mut self) {
        self.particles.clear();
        self.pending.clear();
        self.emitters.clear();
        self.pending_emitters.clear();
        self.gust_emitters.clear();
        self.pending_gust_emitters.clear();
        self.explosions.clear();
    }

    pub fn tick(&mut self, chunks: &ChunkStore, block_state_table: BlockStateTable) {
        let sprites = &self.sprites;
        self.particles
            .retain_mut(|p| p.tick(chunks, block_state_table, sprites));
        self.tick_emitters();
        self.tick_gust_emitters();
        self.particles.append(&mut self.pending);
        self.emitters.append(&mut self.pending_emitters);
        self.gust_emitters.append(&mut self.pending_gust_emitters);
    }

    /// Vanilla `ClientExplosionTracker.track`: an explosion whose block
    /// particles [`Self::tick_explosions`] spawns on the next tick.
    pub fn track_explosion(&mut self, explosion: TrackedExplosion) {
        if !explosion.particles.is_empty() {
            self.explosions.push(explosion);
        }
    }

    /// Vanilla `ClientExplosionTracker.tick`: one block particle per block
    /// the tracked explosions destroyed, at most 512 a tick, each from an
    /// explosion picked by its block count.
    pub fn tick_explosions(
        &mut self,
        chunks: &ChunkStore,
        block_state_table: BlockStateTable,
        camera_pos: DVec3,
    ) {
        let explosions = std::mem::take(&mut self.explosions);
        let block_count = |e: &TrackedExplosion| e.block_count;
        let total = total_weight(&explosions, block_count);
        for _ in 0..total.min(MAX_EXPLOSION_PARTICLES_PER_TICK) {
            let Some(explosion) = weighted_pick(&explosions, total, block_count) else {
                continue;
            };
            let is_air = |at: DVec3| {
                let at = at.floor().as_ivec3();
                let state = chunks.get_block_state(at.x, at.y, at.z);
                block_state_table.block_state_data(state).is_air()
            };
            if let Some((Some(kind), pos, vel)) = explosion.roll_particle(is_air) {
                self.add_server_particle(kind, false, pos, vel, camera_pos);
            }
        }
    }

    /// Vanilla `GustSeedParticle.tick`.
    fn tick_gust_emitters(&mut self) {
        let mut emitters = std::mem::take(&mut self.gust_emitters);
        emitters.retain_mut(|emitter| {
            emitter.tick(|pos| self.push(Particle::gust(pos, false, &self.sprites.gust)))
        });
        self.gust_emitters = emitters;
    }

    /// Vanilla `HugeExplosionSeedParticle.tick`: 6 explosion particles a
    /// tick, each at a triangular-distributed offset of up to 4 blocks per
    /// axis, sized by how far through its life the emitter is.
    fn tick_emitters(&mut self) {
        let frames = self.sprites.explosion;
        let mut emitters = std::mem::take(&mut self.emitters);
        emitters.retain_mut(|emitter| {
            emitter.tick(|pos, size| self.push(Particle::explosion(pos, size, &frames)))
        });
        self.emitters = emitters;
    }

    /// Quad positions are anchor-relative, subtracted in f64 (see
    /// `Camera::anchor`).
    pub fn extract(
        &self,
        partial_tick: f32,
        anchor: DVec3,
        world: &WorldLight,
    ) -> Vec<ParticleQuad> {
        self.particles
            .iter()
            .map(|p| {
                let pos = (p.prev_pos.lerp(p.pos, partial_tick as f64) - anchor).as_vec3();
                let channel = |c: f32| (c * 255.0).round() as u8;
                ParticleQuad {
                    pos: pos.into(),
                    size: p.quad_size(partial_tick),
                    u0: p.u0,
                    u1: p.u1,
                    v0: p.v0,
                    v1: p.v1,
                    color: u32::from_le_bytes([
                        channel(p.color[0]),
                        channel(p.color[1]),
                        channel(p.color[2]),
                        (p.alpha * 255.0).round() as u8,
                    ]),
                    light: p.light_lane(world, partial_tick),
                    translucent: p.kind.translucent(),
                }
            })
            .collect()
    }
}

#[cfg(test)]
impl ParticleStore {
    pub(crate) fn for_tests() -> Self {
        let colormap = || Arc::new(Colormap::fallback());
        Self::new(
            AtlasUVMap::empty_for_tests(),
            colormap(),
            colormap(),
            colormap(),
        )
    }

    /// The position, color and size of each dust particle waiting to go live.
    pub(crate) fn pending_dust(&self) -> impl Iterator<Item = (DVec3, [f32; 3], f32)> {
        self.pending
            .iter()
            .filter(|p| matches!(p.kind, Kind::Dust))
            .map(|p| (p.pos, p.color, p.size))
    }
}

/// `java.util.Random.nextGaussian` (Marsaglia polar method), minus the
/// second-sample cache.
/// `LevelRenderer.addParticleInternal`'s 32-block camera cull.
fn beyond_particle_range(camera_pos: DVec3, pos: DVec3) -> bool {
    camera_pos.distance_squared(pos) > 1024.0
}

pub(crate) fn next_gaussian() -> f64 {
    loop {
        let v1 = 2.0 * fastrand::f64() - 1.0;
        let v2 = 2.0 * fastrand::f64() - 1.0;
        let s = v1 * v1 + v2 * v2;
        if s < 1.0 && s != 0.0 {
            return v1 * (-2.0 * s.ln() / s).sqrt();
        }
    }
}

/// The velocity vanilla throws item crumbs with: a small random push up and
/// sideways, turned by the eater's `x_rot` and `y_rot` (radians, negated).
fn crumb_velocity(x_rot: f64, y_rot: f64) -> DVec3 {
    let d = dvec3(
        (fastrand::f64() - 0.5) * 0.1,
        fastrand::f64() * 0.1 + 0.1,
        0.0,
    );
    util::y_rot(rot_x(d, x_rot), y_rot) + dvec3(0.0, 0.05, 0.0)
}

/// Vanilla `Vec3.xRot`: rotation about the X axis.
fn rot_x(v: DVec3, angle: f64) -> DVec3 {
    let (sin, cos) = angle.sin_cos();
    dvec3(v.x, v.y * cos - v.z * sin, v.y * sin + v.z * cos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn particles_take_vanilla_light_coords() {
        let chunks = ChunkStore::new(8);
        let world = WorldLight {
            chunks: &chunks,
            table: BlockStateTable::native(),
        };
        let region = AtlasRegion::UNIT;
        let terrain = Particle::terrain(DVec3::new(0.5, 64.0, 0.5), DVec3::ZERO, region, [1.0; 3]);
        // No chunk loaded: `Particle.getLightCoords`' sky-only fallback.
        assert_eq!(terrain.light(&world), LightLevels::new(15, 0));
        let end_rod = Particle::end_rod(DVec3::ZERO, DVec3::ZERO, &[region; 8]);
        assert_eq!(end_rod.light(&world), LightLevels::FULL_BRIGHT);
        let smoke = Particle::smoke(DVec3::new(0.5, 64.0, 0.5), DVec3::ZERO, &[region; 8], 1.0);
        assert_eq!(smoke.light(&world), LightLevels::new(15, 0));
        let poof = Particle::poof(DVec3::new(0.5, 64.0, 0.5), DVec3::ZERO, &[region; 8]);
        assert_eq!(poof.light(&world), LightLevels::new(15, 0));
        let explosion = Particle::explosion(DVec3::ZERO, 1.0, &[region; 16]);
        assert_eq!(explosion.light(&world), LightLevels::FULL_BRIGHT);
    }

    /// `ParticleTypes.ITEM` scales the base velocity by 0.1 before adding the
    /// spread; `ITEM_SNOWBALL` keeps it whole.
    #[test]
    fn a_thrown_item_break_takes_its_providers_velocity() {
        // The base velocity's bounds (`Particle`'s constructor): 0.18 across,
        // -0.08 to 0.28 up.
        let within = |v: DVec3, scale: f64, spread: f64| {
            let reach = 0.18 * scale + spread / 2.0;
            v.x.abs() <= reach
                && v.z.abs() <= reach
                && (-0.08 * scale - spread / 2.0..=0.28 * scale + spread / 2.0).contains(&v.y)
        };
        let region = AtlasRegion::UNIT;
        let mut snowball_rose = false;
        for _ in 0..200 {
            let egg = Particle::item_break(DVec3::ZERO, ItemBreak::Item(EGG_BREAK_SPREAD), region);
            assert!(within(egg.vel, 0.1, EGG_BREAK_SPREAD), "{}", egg.vel);
            let item = Particle::item_break(DVec3::ZERO, ItemBreak::Item(0.0), region);
            assert!(within(item.vel, 0.1, 0.0), "{}", item.vel);
            let snowball = Particle::item_break(DVec3::ZERO, ItemBreak::Snowball, region);
            assert!(within(snowball.vel, 1.0, 0.0), "{}", snowball.vel);
            snowball_rose |= snowball.vel.y > 0.05;
        }
        assert!(snowball_rose);
    }

    /// Distinguishable frames, `u_min` being the frame's index.
    fn numbered_frames<const N: usize>() -> [AtlasRegion; N] {
        std::array::from_fn(|i| AtlasRegion {
            u_min: i as f32,
            ..AtlasRegion::UNIT
        })
    }

    fn sprites() -> ParticleSprites {
        ParticleSprites {
            end_rod: numbered_frames(),
            generic: numbered_frames(),
            explosion: numbered_frames(),
            nautilus: AtlasRegion::UNIT,
            flame: AtlasRegion::UNIT,
            soul_fire_flame: AtlasRegion::UNIT,
            ominous_spawning: AtlasRegion::UNIT,
            crit: AtlasRegion::UNIT,
            bubble: AtlasRegion::UNIT,
            dragon_breath: numbered_frames(),
            gust: numbered_frames(),
            small_gust: numbered_frames(),
        }
    }

    #[test]
    fn an_ominous_spawning_particle_flies_straight_fading_to_white() {
        let chunks = ChunkStore::new(8);
        let sprites = sprites();
        let end = DVec3::new(0.5, 64.0, 0.5);
        let offset = DVec3::new(0.4, -0.2, 0.6);
        let mut p = Particle::fly_straight(end, offset, &sprites.ominous_spawning);
        assert_eq!(p.pos, end + offset);
        assert!((25..30).contains(&p.lifetime));
        assert!(p.tick(&chunks, BlockStateTable::native(), &sprites));
        assert!(p.color[0] < 0.35);
        while p.tick(&chunks, BlockStateTable::native(), &sprites) {}
        assert_eq!(p.pos, end);
        assert_eq!(p.color, [1.0; 3]);
    }

    #[test]
    fn a_flame_rises_shrinking_and_brightening() {
        let chunks = ChunkStore::new(8);
        let world = WorldLight {
            chunks: &chunks,
            table: BlockStateTable::native(),
        };
        let sprites = sprites();
        let mut flame = Particle::flame(DVec3::new(0.5, 64.0, 0.5), DVec3::ZERO, &sprites.flame);
        assert!((4..=44).contains(&flame.lifetime));
        let young = (flame.quad_size(0.0), flame.light_lane(&world, 0.0));
        assert_eq!(young.0, flame.size);
        assert_eq!(young.1, LightLevels::new(15, 0).lane());
        flame.age = flame.lifetime;
        let old = (flame.quad_size(0.0), flame.light_lane(&world, 0.0));
        assert_eq!(old.0, flame.size * 0.5);
        assert_eq!(old.1, LightLevels::new(15, 0).lane() + SMOOTH_LIGHT_MAX);
    }

    #[test]
    fn a_flame_loses_its_spawn_nudge_on_its_first_move() {
        let chunks = ChunkStore::new(8);
        let sprites = sprites();
        let start = DVec3::new(0.5, 64.0, 0.5);
        let mut flame = Particle::flame(start, DVec3::ZERO, &sprites.flame);
        assert_eq!(flame.prev_pos, start);
        let vel = flame.vel;
        flame.tick(&chunks, BlockStateTable::native(), &sprites);
        assert_eq!(flame.pos, start + vel);
    }

    #[test]
    fn a_nautilus_flies_to_its_point_sagging_and_brightening() {
        let chunks = ChunkStore::new(8);
        let world = WorldLight {
            chunks: &chunks,
            table: BlockStateTable::native(),
        };
        let sprites = sprites();
        let (end, offset) = (DVec3::new(0.5, 64.0, 0.5), DVec3::new(2.0, -1.0, 0.0));
        let mut nautilus = Particle::fly_towards(end, offset, &sprites.nautilus);
        assert_eq!(nautilus.pos, end + offset);
        assert!((30..40).contains(&nautilus.lifetime));
        assert_eq!(
            nautilus.light_lane(&world, 0.0),
            LightLevels::new(15, 0).lane()
        );
        while nautilus.tick(&chunks, BlockStateTable::native(), &sprites) {}
        assert_eq!(nautilus.pos, end - DVec3::Y * f64::from(1.2_f32));
        assert_eq!(
            nautilus.light_lane(&world, 0.0),
            LightLevels::new(15, 0).lane() + SMOOTH_LIGHT_MAX
        );
    }

    /// `HugeExplosionParticle`'s constructor: a lifetime of 6 to 9, a grey
    /// from 0.4 to 1, and a quad of `2 * (1 - size * 0.5)`.
    #[test]
    fn explosion_takes_the_huge_explosion_constructor_values() {
        for _ in 0..200 {
            let p = Particle::explosion(DVec3::ZERO, 1.0, &numbered_frames());
            assert!((6..=9).contains(&p.lifetime));
            assert!((0.4..=1.0).contains(&p.color[0]));
            assert_eq!(p.color[0], p.color[2]);
            assert_eq!(p.size, 1.0);
        }
        assert_eq!(
            Particle::explosion(DVec3::ZERO, 0.0, &numbered_frames()).size,
            2.0
        );
        assert_eq!(
            Particle::explosion(DVec3::ZERO, 0.5, &numbered_frames()).size,
            1.5
        );
    }

    #[test]
    fn explosion_stays_put_and_walks_its_sixteen_frames() {
        let chunks = ChunkStore::new(8);
        let sprites = sprites();
        let mut p = Particle::explosion(dvec3(1.0, 2.0, 3.0), 1.0, &sprites.explosion);
        p.lifetime = 8;
        let mut seen = Vec::new();
        while p.tick(&chunks, BlockStateTable::native(), &sprites) {
            seen.push(p.u0);
            assert_eq!(p.pos, dvec3(1.0, 2.0, 3.0));
        }
        // `SpriteSet.get`: `age * 15 / 8` for ages 1 to 8.
        assert_eq!(seen, [1.0, 3.0, 5.0, 7.0, 9.0, 11.0, 13.0, 15.0]);
        assert!(!p.kind.translucent());
    }

    /// `HugeExplosionSeedParticle`: 6 particles a tick for 8 ticks, sized by
    /// `age / 8`, within 4 blocks of the center on each axis.
    #[test]
    fn explosion_emitter_scatters_six_a_tick_for_eight_ticks() {
        let mut emitter = ExplosionEmitter {
            pos: dvec3(10.0, 20.0, 30.0),
            age: 0,
        };
        for tick in 0..8 {
            let mut spawned = Vec::new();
            let alive = emitter.tick(|pos, size| spawned.push((pos, size)));
            assert_eq!(alive, tick < 7);
            assert_eq!(spawned.len(), 6);
            for (pos, size) in spawned {
                assert_eq!(size, f64::from(tick as f32 / 8.0));
                assert!((pos - emitter.pos).abs().max_element() <= 4.0);
            }
        }
    }

    /// `ExplodeParticle`'s constructor: a grey from 0.7 to 1, a quad up to
    /// 0.7 wide, a lifetime of 18 to 82, the -0.1 gravity and 0.9 friction,
    /// and the spawn velocity plus at most 0.05 of jitter an axis.
    #[test]
    fn poof_takes_the_explode_constructor_values() {
        let given = dvec3(0.5, -0.25, 1.0);
        for _ in 0..200 {
            let p = Particle::poof(DVec3::ZERO, given, &numbered_frames());
            assert!((0.7..=1.0).contains(&p.color[0]));
            assert!((0.1..=0.7).contains(&p.size), "{}", p.size);
            assert!((18..=82).contains(&p.lifetime), "{}", p.lifetime);
            assert_eq!(p.gravity, f64::from(-0.1f32));
            assert_eq!(p.friction, f64::from(0.9f32));
            assert!((p.vel - given).abs().max_element() <= 0.05 + 1e-6);
            assert!(!p.kind.translucent());
        }
    }

    fn block_particles(weights: &[i32]) -> TrackedExplosion {
        TrackedExplosion {
            center: dvec3(10.0, 64.0, -10.0),
            radius: 4.0,
            block_count: 100,
            particles: weights
                .iter()
                .map(|&weight| ExplosionBlockParticle {
                    kind: Some(ServerParticleKind::Smoke),
                    scaling: 0.5,
                    speed: 2.0,
                    weight,
                })
                .collect(),
        }
    }

    /// `ClientExplosionTracker.addParticle`: inside the sphere (scaled), flying
    /// outward at `(0.5 / (d / r + 0.1) * a * b + 0.3) * speed`, never from a
    /// point that isn't air.
    #[test]
    fn block_particles_start_in_the_blast_and_fly_outward() {
        let explosion = block_particles(&[1]);
        for _ in 0..500 {
            assert!(explosion.roll_particle(|_| false).is_none());
            let (kind, pos, vel) = explosion.roll_particle(|_| true).unwrap();
            assert!(matches!(kind, Some(ServerParticleKind::Smoke)));
            let out = pos - explosion.center;
            assert!(out.length() <= 4.0 * 0.5 + 1e-5, "{}", out.length());
            assert!((0.3 * 2.0 - 1e-5..=5.3 * 2.0 + 1e-5).contains(&vel.length()));
            // Outward: along the offset (unless it rounded to nothing).
            if out.length() > 1e-6 {
                assert!(out.normalize().dot(vel.normalize()) > 0.999);
            }
        }
    }

    /// `WeightedList.getRandomOrThrow` by weight: a zero-weight entry is
    /// never picked, and no weight at all picks nothing.
    #[test]
    fn block_particles_pick_by_weight() {
        let mut explosion = block_particles(&[0, 1]);
        explosion.particles[0].kind = Some(ServerParticleKind::Poof);
        for _ in 0..200 {
            let (kind, ..) = explosion.roll_particle(|_| true).unwrap();
            assert!(matches!(kind, Some(ServerParticleKind::Smoke)));
        }
        assert!(block_particles(&[0, 0]).roll_particle(|_| true).is_none());
    }

    /// A zero-radius blast gives its particle a NaN velocity, as vanilla's
    /// does, and ticks through its life without panicking.
    #[test]
    fn zero_radius_block_particle_ticks_out() {
        let mut explosion = block_particles(&[1]);
        explosion.radius = 0.0;
        let (_, pos, vel) = explosion.roll_particle(|_| true).unwrap();
        assert!(vel.is_nan());
        let sprites = sprites();
        let mut p = Particle::smoke(pos, vel, &sprites.generic, 1.0);
        let chunks = ChunkStore::with_origin_chunk();
        while p.tick(&chunks, BlockStateTable::native(), &sprites) {}
    }

    /// `BubbleParticle`'s constructor: a fifth of the spawn velocity plus up
    /// to 0.02 of jitter an axis, a lifetime of at least 8, and the quad scaled
    /// to 0.2 to 0.8 of the default 0.1 to 0.2.
    #[test]
    fn bubble_takes_the_bubble_constructor_values() {
        for _ in 0..64 {
            let p = Particle::bubble(DVec3::ZERO, DVec3::new(1.0, 0.0, -1.0), &AtlasRegion::UNIT);
            assert!((p.vel.x - 0.2).abs() <= 0.02 + 1e-6);
            assert!(p.vel.y.abs() <= 0.02 + 1e-6);
            assert!((p.vel.z + 0.2).abs() <= 0.02 + 1e-6);
            assert!(p.lifetime >= 8);
            assert!((0.02 - 1e-6..=0.16 + 1e-6).contains(&p.size));
            assert!(matches!(p.kind, Kind::Bubble) && !p.kind.translucent());
        }
    }

    /// `CritParticle`: born a tick old and yellowing, 4 to 10 ticks to live,
    /// moving at 40% of its spawn velocity.
    #[test]
    fn crit_takes_the_crit_constructor_values() {
        let chunks = ChunkStore::new(8);
        let sprites = sprites();
        let start = DVec3::new(0.5, 64.5, 0.5);
        for _ in 0..64 {
            let mut p = Particle::crit(start, DVec3::new(1.0, 0.0, 0.0), &sprites.crit);
            assert_eq!((p.age, p.prev_pos), (1, start));
            assert!((4..=10).contains(&p.lifetime));
            assert!((0.4 - 0.018..=0.4 + 0.018).contains(&(p.pos.x - start.x)));
            assert!((0.075 - 1e-6..=0.15 + 1e-6).contains(&p.size));
            assert!((0.6..=0.9).contains(&p.color[0]));
            assert!((p.color[1] / p.color[0] - 0.96).abs() < 1e-6);
            assert!((p.color[2] / p.color[0] - 0.9).abs() < 1e-6);
            let (from, vel) = (p.pos, p.vel);
            assert!(p.tick(&chunks, BlockStateTable::native(), &sprites));
            assert!((p.pos - (from + vel - DVec3::Y * 0.02)).length() < 1e-9);
        }
    }

    /// `GustParticle`: 12 to 15 ticks, a quad of 1, or 0.15 for the small one.
    #[test]
    fn gust_takes_the_gust_constructor_values() {
        for _ in 0..64 {
            let gust = Particle::gust(DVec3::ZERO, false, &numbered_frames::<12>());
            assert!((12..16).contains(&gust.lifetime));
            assert_eq!(gust.size, 1.0);
            let small = Particle::gust(DVec3::ZERO, true, &numbered_frames::<7>());
            assert_eq!(small.size, GUST_SMALL_SCALE);
        }
    }

    /// `GustSeedParticle.tick`: three gusts every `delay + 1` ticks, and it
    /// is spent after tick `lifetime`.
    #[test]
    fn gust_emitters_spawn_on_their_delay_until_their_lifetime() {
        let spawned = |kind: GustEmitterKind| {
            let mut emitter = GustEmitter::new(DVec3::ZERO, kind);
            let mut counts = Vec::new();
            loop {
                let mut n = 0;
                let alive = emitter.tick(|_| n += 1);
                counts.push(n);
                if !alive {
                    return counts;
                }
            }
        };
        assert_eq!(spawned(GUST_EMITTER_LARGE), [3; 8]);
        assert_eq!(spawned(GUST_EMITTER_SMALL), [3, 0, 0, 3]);
    }

    /// `BubbleParticle.tick` removes the bubble the tick it is out of water.
    #[test]
    fn bubble_pops_outside_water() {
        let chunks = ChunkStore::with_origin_chunk();
        let mut p = Particle::bubble(dvec3(0.5, 64.0, 0.5), DVec3::ZERO, &AtlasRegion::UNIT);
        p.lifetime = 100;
        assert!(!p.tick(&chunks, BlockStateTable::native(), &sprites()));
    }

    /// `ParticleTypes`' registration order names the ids the server sends.
    #[test]
    fn the_server_particle_ids_name_their_kinds() {
        use pomme_protocol::registries::{ClientRegistry, RegistryTable};
        let named = |name: &str| {
            RegistryTable::native()
                .id_of(ClientRegistry::ParticleType, name)
                .and_then(ServerParticleKind::from_id)
        };
        for (name, kind) in [
            ("smoke", ServerParticleKind::Smoke),
            ("large_smoke", ServerParticleKind::LargeSmoke),
            ("flame", ServerParticleKind::Flame),
            ("crit", ServerParticleKind::Crit),
            ("end_rod", ServerParticleKind::EndRod),
            ("poof", ServerParticleKind::Poof),
            ("explosion", ServerParticleKind::Explosion),
            ("explosion_emitter", ServerParticleKind::ExplosionEmitter),
            ("bubble", ServerParticleKind::Bubble),
            ("dragon_breath", ServerParticleKind::DragonBreath(1.0)),
            ("dust", ServerParticleKind::REDSTONE),
            ("gust", ServerParticleKind::Gust),
            ("small_gust", ServerParticleKind::SmallGust),
            ("gust_emitter_large", ServerParticleKind::GustEmitterLarge),
            ("gust_emitter_small", ServerParticleKind::GustEmitterSmall),
        ] {
            assert_eq!(named(name), Some(kind), "{name}");
        }
    }

    /// `LargeSmokeParticle`: the smoke at 2.5 times the size, living as
    /// much longer.
    #[test]
    fn large_smoke_is_smoke_two_and_a_half_times_over() {
        for _ in 0..200 {
            let p = Particle::smoke(
                DVec3::ZERO,
                DVec3::ZERO,
                &numbered_frames(),
                LARGE_SMOKE_SCALE,
            );
            assert!((20..=100).contains(&p.lifetime), "{}", p.lifetime);
            let size = 0.75 * LARGE_SMOKE_SCALE;
            assert!(p.size >= 0.1 * 0.5 * 2.0 * size && p.size <= 0.1 * 2.0 * size);
        }
    }

    /// `BaseAshSmokeParticle`'s constructor, as `SmokeParticle` calls it: a
    /// grey up to 0.3, a lifetime of `8 / (0.2..1.0)`, an upward drift from
    /// the -0.1 gravity and the 0.96 friction.
    #[test]
    fn smoke_takes_the_ash_constructor_values() {
        for _ in 0..200 {
            let p = Particle::smoke(DVec3::ZERO, DVec3::ZERO, &numbered_frames(), 1.0);
            assert!(p.color[0] <= 0.3 && p.color.iter().all(|&c| c == p.color[0]));
            assert!((8..=40).contains(&p.lifetime), "{}", p.lifetime);
            assert!(p.size >= 0.1 * 0.5 * 2.0 * 0.75 && p.size <= 0.1 * 2.0 * 0.75);
            assert_eq!(p.gravity, f64::from(-0.1f32));
            assert_eq!(p.friction, f64::from(0.96f32));
            assert!(p.speed_up_when_y_blocked);
            assert!(matches!(p.kind, Kind::Smoke) && !p.kind.translucent());
            // The 7-argument constructor's jitter, scaled to 10%.
            // speed is at most (1 + 1 + 1) * 0.15, shrunk by the 0.4 factor.
            let reach = 0.45 * 0.4 * 0.1;
            assert!(p.vel.x.abs() <= reach && p.vel.z.abs() <= reach);
            assert!((p.vel.y - 0.01).abs() <= reach);
        }
    }

    /// `DragonBreathParticle`'s constructor, and `setPower` scaling the
    /// velocity around the 0.1 lift.
    #[test]
    fn dragon_breath_takes_its_constructor_values_and_power() {
        for _ in 0..200 {
            let vel = dvec3(1.0, 0.6, -2.0);
            let p = Particle::dragon_breath(DVec3::ZERO, vel, 3.0, &numbered_frames());
            assert!((0.7176..=0.8746).contains(&p.color[0]) && p.color[1] == 0.0);
            assert!((0.8235..=0.9765).contains(&p.color[2]));
            assert!((20..=100).contains(&p.lifetime), "{}", p.lifetime);
            assert!(p.size >= 0.1 * 0.75 && p.size <= 0.1 * 2.0 * 0.75);
            assert!(p.vel.abs_diff_eq(dvec3(3.0, 1.6, -6.0), 1e-6), "{}", p.vel);
        }
    }

    /// `DragonBreathParticle.tick`: it drifts through blocks at a steady y
    /// speed, slowing sideways, or gaining on the friction while level.
    #[test]
    fn dragon_breath_drifts_through_blocks_over_three_frames() {
        let table = BlockStateTable::native();
        let chunks = ChunkStore::with_origin_chunk();
        chunks.set_block_state(0, 64, 0, table.find_state("stone", &[]), table);
        let sprites = sprites();
        let start = dvec3(0.5, 65.0, 0.5);
        let ticked = |vel: DVec3| {
            let mut p = Particle::dragon_breath(start, vel, 1.0, &sprites.dragon_breath);
            p.lifetime = 2;
            assert!(p.tick(&chunks, table, &sprites));
            p
        };
        let friction = f64::from(0.96f32);
        let falling = ticked(dvec3(0.1, -0.5, 0.0));
        assert!(falling.pos.abs_diff_eq(dvec3(0.6, 64.5, 0.5), 1e-9));
        assert!(
            falling
                .vel
                .abs_diff_eq(dvec3(0.1 * friction, -0.5, 0.0), 1e-9)
        );
        assert_eq!(falling.u0, 1.0);
        let mut level = ticked(dvec3(0.1, 0.0, 0.0));
        assert!((level.vel.x - 0.1 * 1.1 * friction).abs() < 1e-9);
        assert!(level.tick(&chunks, table, &sprites));
        assert_eq!(level.u0, 2.0);
        assert!(!level.tick(&chunks, table, &sprites));
    }

    /// `SpriteSet.get(age, lifetime)`: `age * (frames - 1) / lifetime`.
    #[test]
    fn smoke_walks_through_its_frames_by_age() {
        let sprites = sprites();
        let mut p = Particle::smoke(DVec3::ZERO, DVec3::ZERO, &sprites.generic, 1.0);
        p.lifetime = 16;
        let chunks = ChunkStore::new(8);
        let table = BlockStateTable::native();
        assert_eq!(p.u0, 0.0);
        for age in 1..=16 {
            assert!(p.tick(&chunks, table, &sprites));
            assert_eq!(p.age, age);
            assert_eq!(p.u0, (age as usize * 7 / 16) as f32, "age {age}");
        }
        assert!(!p.tick(&chunks, table, &sprites));
    }

    /// `BaseAshSmokeParticle.getQuadSize`: full size from 1/32 of its life.
    #[test]
    fn smoke_grows_in_over_its_first_thirty_second() {
        let mut p = Particle::smoke(DVec3::ZERO, DVec3::ZERO, &numbered_frames(), 1.0);
        (p.size, p.lifetime, p.age) = (0.2, 32, 0);
        assert_eq!(p.quad_size(0.0), 0.0);
        assert_eq!(p.quad_size(0.5), 0.1);
        assert_eq!(p.quad_size(1.0), 0.2);
        p.age = 10;
        assert_eq!(p.quad_size(0.0), 0.2);
    }

    /// `Particle.speedUpWhenYMotionIsBlocked`: smoke rising into a block
    /// above it, whose y doesn't change this tick, has its horizontal motion
    /// multiplied by 1.1 before the friction; in the open it rises instead.
    #[test]
    fn smoke_speeds_up_sideways_when_blocked_above() {
        let table = BlockStateTable::native();
        let sprites = sprites();
        let rise = |chunks: &ChunkStore| {
            let mut p = Particle::smoke(dvec3(0.5, 64.8, 0.5), DVec3::ZERO, &sprites.generic, 1.0);
            p.lifetime = 100;
            p.vel = dvec3(0.01, 0.0, 0.0);
            assert!(p.tick(chunks, table, &sprites));
            p
        };
        let open = rise(&ChunkStore::with_origin_chunk());
        assert!(open.pos.y > 64.8);
        assert!((open.vel.x - 0.01 * f64::from(0.96f32)).abs() < 1e-12);

        let chunks = ChunkStore::with_origin_chunk();
        chunks.set_block_state(0, 65, 0, table.find_state("stone", &[]), table);
        let blocked = rise(&chunks);
        assert_eq!(blocked.pos.y, 64.8);
        assert!((blocked.vel.x - 0.01 * 1.1 * f64::from(0.96f32)).abs() < 1e-12);
    }

    fn red_dust(pos: DVec3, scale: f32) -> Particle {
        Particle::dust(pos, DVec3::ZERO, 0x00FF_0000, scale, &numbered_frames())
    }

    #[test]
    fn dust_takes_the_redstone_dust_constructor_values() {
        for _ in 0..200 {
            let p = red_dust(DVec3::ZERO, 1.0);
            assert!(matches!(p.kind, Kind::Dust) && !p.kind.translucent());
            assert_eq!(p.friction, f64::from(0.96f32));
            assert!(p.speed_up_when_y_blocked);
            assert!((8..=40).contains(&p.lifetime), "{}", p.lifetime);
            assert!(p.size >= 0.1 * 0.5 * 2.0 * 0.75 && p.size <= 0.1 * 2.0 * 0.75);
            assert!(
                (0.48 - 1e-6..=1.0 + 1e-6).contains(&p.color[0]),
                "{:?}",
                p.color
            );
            assert_eq!((p.color[1], p.color[2]), (0.0, 0.0));
            let reach = 0.45 * 0.4 * 0.1;
            assert!(p.vel.x.abs() <= reach && p.vel.z.abs() <= reach);
            assert!((p.vel.y - 0.01).abs() <= reach);
            assert_eq!(p.u0, 0.0);
        }

        // `ScalableParticleOptionsBase` clamps the scale to 0.01..=4.0.
        let tiny = red_dust(DVec3::ZERO, 0.0);
        assert_eq!(tiny.lifetime, 1);
        assert!(tiny.size <= 0.1 * 2.0 * 0.75 * 0.01);
        let huge = red_dust(DVec3::ZERO, 100.0);
        assert!(huge.lifetime >= 32, "{}", huge.lifetime);
        assert!(huge.size <= 0.1 * 2.0 * 0.75 * 4.0);
    }

    #[test]
    fn dust_walks_its_frames_grows_in_and_slows_on_the_ground() {
        let chunks = ChunkStore::new(8);
        let table = BlockStateTable::native();
        let sprites = sprites();
        let mut p = red_dust(DVec3::ZERO, 1.0);
        p.lifetime = 16;
        for age in 1..=16 {
            assert!(p.tick(&chunks, table, &sprites));
            assert_eq!(p.u0, (age as usize * 7 / 16) as f32, "age {age}");
        }
        assert!(!p.tick(&chunks, table, &sprites));

        let mut growth = red_dust(DVec3::ZERO, 1.0);
        (growth.size, growth.lifetime, growth.age) = (0.2, 32, 0);
        assert_eq!(growth.quad_size(0.0), 0.0);
        assert_eq!(growth.quad_size(0.5), 0.1);
        assert_eq!(growth.quad_size(1.0), 0.2);

        let mut moving = red_dust(dvec3(0.5, 64.0, 0.5), 1.0);
        moving.lifetime = 100;
        moving.vel = dvec3(0.01, 0.0, 0.0);
        assert!(moving.tick(&chunks, table, &sprites));
        assert!((moving.vel.x - 0.01 * 1.1 * f64::from(0.96f32)).abs() < 1e-12);
        assert_eq!(moving.pos, dvec3(0.51, 64.0, 0.5));
    }

    #[test]
    fn dust_sprites_are_lighted() {
        let chunks = ChunkStore::new(8);
        let world = WorldLight {
            chunks: &chunks,
            table: BlockStateTable::native(),
        };
        let dust = red_dust(dvec3(0.5, 64.0, 0.5), 1.0);
        assert_eq!(dust.light(&world), LightLevels::new(15, 0));
    }

    #[test]
    fn dust_is_culled_past_thirty_two_blocks() {
        let mut store = ParticleStore::for_tests();
        let dust = ServerParticleKind::REDSTONE;
        for (away, spawned) in [(33.0, 0), (31.0, 1)] {
            store.add_server_particle(dust, false, DVec3::X * away, DVec3::ZERO, DVec3::ZERO);
            assert_eq!(store.pending_dust().count(), spawned);
        }
    }
}
