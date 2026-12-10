//! COMPAT: Vanilla's client.renderer.LevelEventHandler owns dispatch, sounds,
//! particles, and other client effects. This module currently contains only
//! particle emission helpers; dispatch remains in app/core.rs. Revisit its
//! placement when porting the broader Vanilla handler.

use std::rc::Rc;

use glam::DVec3;

use super::block::model::Direction;
use super::level::LevelContext;
use crate::particles::power_particle_option::PowerParticleOption;
use crate::particles::types::{ParticleType, SimpleParticleType};
use crate::position::BlockPos;
use crate::util::random_source::RandomSource;

pub(crate) fn shoot_particles(
    level: &mut LevelContext<'_>,
    pos: BlockPos,
    data: u32,
    smoke: &SimpleParticleType,
) {
    // Vanilla takes the signed remainder before abs, including for i32::MIN.
    let direction = Direction::VALUES[((data as i32) % 6).unsigned_abs() as usize];
    let [nx, ny, nz] = direction.offset().map(f64::from);
    let random = level.get_random().clone();

    for _ in 0..10 {
        let pow = random.next_double() * 0.2 + 0.01;
        // Preserve Vanilla's vertical Y scatter and horizontal cross-axis
        // scatter.
        let x =
            f64::from(pos.x) + nx * 0.6 + 0.5 + nx * 0.01 + (random.next_double() - 0.5) * nz * 0.5;
        let y =
            f64::from(pos.y) + ny * 0.6 + 0.5 + ny * 0.01 + (random.next_double() - 0.5) * ny * 0.5;
        let z =
            f64::from(pos.z) + nz * 0.6 + 0.5 + nz * 0.01 + (random.next_double() - 0.5) * nx * 0.5;
        let vx = nx * pow + next_gaussian(&random) * 0.01;
        let vy = ny * pow + next_gaussian(&random) * 0.01;
        let vz = nz * pow + next_gaussian(&random) * 0.01;
        level.add_particle(smoke, DVec3::new(x, y, z), DVec3::new(vx, vy, vz));
    }
}

pub(crate) fn spawner_particles(
    level: &mut LevelContext<'_>,
    pos: BlockPos,
    smoke: &SimpleParticleType,
    flame: &SimpleParticleType,
) {
    let random = level.get_random().clone();
    for _ in 0..20 {
        let x = f64::from(pos.x) + 0.5 + (random.next_double() - 0.5) * 2.0;
        let y = f64::from(pos.y) + 0.5 + (random.next_double() - 0.5) * 2.0;
        let z = f64::from(pos.z) + 0.5 + (random.next_double() - 0.5) * 2.0;
        let position = DVec3::new(x, y, z);
        level.add_particle(smoke, position, DVec3::ZERO);
        level.add_particle(flame, position, DVec3::ZERO);
    }
}

// COMPAT: uncached polar sampling on the shared LEVEL stream preserves the
// distribution and draw purposes, not Java's cached Gaussian/raw seeded
// sequence.
fn next_gaussian(random: &RandomSource) -> f64 {
    loop {
        let v1 = 2.0 * random.next_double() - 1.0;
        let v2 = 2.0 * random.next_double() - 1.0;
        let s = v1 * v1 + v2 * v2;
        if s > 0.0 && s < 1.0 {
            return v1 * (-2.0 * s.ln() / s).sqrt();
        }
    }
}

pub(crate) fn spawn_particle_in_block(
    level: &mut LevelContext<'_>,
    pos: BlockPos,
    count: i32,
    particle: &SimpleParticleType,
) {
    let state = level.get_block_state(pos);
    let data = level.block_state_table().block_state_data(state);
    let spread_height = if data.is_air() {
        1.0
    } else {
        let max_y = crate::physics::block_shape::outline_shape(data)
            .iter()
            .map(|bounds| bounds[4])
            .fold(f64::NEG_INFINITY, f64::max);
        let delta_y = data.outline_shape_position(pos.x, 0, pos.z).y;
        max_y + delta_y
    };
    let random = level.get_random().clone();

    for _ in 0..count {
        let vx = next_gaussian(&random) * 0.02;
        let vy = next_gaussian(&random) * 0.02;
        let vz = next_gaussian(&random) * 0.02;
        let x = f64::from(pos.x) + 0.0 + random.next_double() * 0.5 * 2.0;
        let y = f64::from(pos.y) + random.next_double() * spread_height;
        let z = f64::from(pos.z) + 0.0 + random.next_double() * 0.5 * 2.0;
        level.add_particle(particle, DVec3::new(x, y, z), DVec3::new(vx, vy, vz));
    }
}

pub(crate) fn composter_fill_particles(
    level: &mut LevelContext<'_>,
    pos: BlockPos,
    composter: &SimpleParticleType,
) {
    let state = level.get_block_state(pos);
    let random = level.get_random().clone();
    // COMPAT: sound playback is deferred, but its LEVEL seed draw is
    // unconditional, even when muted or distant. Success data only selects the
    // omitted sound.
    let _ = random.next_long();
    let data = level.block_state_table().block_state_data(state);
    let origin = DVec3::new(f64::from(pos.x), 0.0, f64::from(pos.z));
    let delta = data.outline_shape_position(pos.x, 0, pos.z) - origin;
    let center_height = crate::physics::block_shape::outline_shape(data)
        .iter()
        .filter(|bounds| {
            bounds[0] + delta.x <= 0.5
                && 0.5 < bounds[3] + delta.x
                && bounds[2] + delta.z <= 0.5
                && 0.5 < bounds[5] + delta.z
        })
        .map(|bounds| bounds[4])
        .fold(f64::NEG_INFINITY, f64::max)
        + delta.y
        + 0.03125;

    for _ in 0..10 {
        let vx = next_gaussian(&random) * 0.02;
        let vy = next_gaussian(&random) * 0.02;
        let vz = next_gaussian(&random) * 0.02;
        let x = f64::from(pos.x) + 0.1875 + 0.625 * f64::from(random.next_float());
        let y = f64::from(pos.y)
            + center_height
            + f64::from(random.next_float()) * (1.0 - center_height);
        let z = f64::from(pos.z) + 0.1875 + 0.625 * f64::from(random.next_float());
        level.add_particle(composter, DVec3::new(x, y, z), DVec3::new(vx, vy, vz));
    }
}

pub(crate) fn spawn_particles_on_block_faces(
    level: &mut LevelContext<'_>,
    pos: BlockPos,
    particle: &SimpleParticleType,
    particle_count: std::ops::RangeInclusive<usize>,
) {
    let random = level.get_random().clone();
    let center = DVec3::new(
        f64::from(pos.x) + 0.5,
        f64::from(pos.y) + 0.5,
        f64::from(pos.z) + 0.5,
    );
    let min = *particle_count.start();
    let max = *particle_count.end();
    for direction in Direction::VALUES {
        let count = random.next_int(max - min + 1) + min;
        let step = direction.offset();
        for _ in 0..count {
            let speed = DVec3::new(
                random.next_double() * (0.5 - (-0.5)) + (-0.5),
                random.next_double() * (0.5 - (-0.5)) + (-0.5),
                random.next_double() * (0.5 - (-0.5)) + (-0.5),
            );
            let mut position = center;
            let mut velocity = speed;
            for axis in 0..3 {
                position[axis] += if step[axis] == 0 {
                    random.next_double() * (0.5 - (-0.5)) + (-0.5)
                } else {
                    f64::from(step[axis]) * 0.55
                };
                if step[axis] != 0 {
                    velocity[axis] = 0.0;
                }
            }
            level.add_particle(particle, position, velocity);
        }
    }
}

pub(crate) fn electric_spark_particles(
    level: &mut LevelContext<'_>,
    pos: BlockPos,
    data: u32,
    particle: &SimpleParticleType,
) {
    let axis = data as i32;
    if !(0..3).contains(&axis) {
        spawn_particles_on_block_faces(level, pos, particle, 3..=5);
        return;
    }

    let center = DVec3::new(
        f64::from(pos.x) + 0.5,
        f64::from(pos.y) + 0.5,
        f64::from(pos.z) + 0.5,
    );
    let step_x = axis == 0;
    let step_y = axis == 1;
    let step_z = axis == 2;
    let random = level.get_random().clone();
    let count = random.next_int(10) + 10;
    for _ in 0..count {
        let x = center.x
            + (random.next_double() * (1.0 - (-1.0)) + (-1.0)) * if step_x { 0.5 } else { 0.125 };
        let y = center.y
            + (random.next_double() * (1.0 - (-1.0)) + (-1.0)) * if step_y { 0.5 } else { 0.125 };
        let z = center.z
            + (random.next_double() * (1.0 - (-1.0)) + (-1.0)) * if step_z { 0.5 } else { 0.125 };
        let vx = if step_x {
            random.next_double() * (1.0 - (-1.0)) + (-1.0)
        } else {
            0.0
        };
        let vy = if step_y {
            random.next_double() * (1.0 - (-1.0)) + (-1.0)
        } else {
            0.0
        };
        let vz = if step_z {
            random.next_double() * (1.0 - (-1.0)) + (-1.0)
        } else {
            0.0
        };
        level.add_particle(particle, DVec3::new(x, y, z), DVec3::new(vx, vy, vz));
    }
}

pub(crate) fn spawn_smash_attack_particles(
    level: &mut LevelContext<'_>,
    pos: BlockPos,
    count: i32,
    particle_type: &std::rc::Rc<
        crate::particles::types::ParticleType<
            crate::particles::block_particle_option::BlockParticleOption,
        >,
    >,
) {
    let center = DVec3::new(
        f64::from(pos.x) + 0.5,
        f64::from(pos.y) + 0.5 + 0.5,
        f64::from(pos.z) + 0.5,
    );
    let state = level.get_block_state(pos);
    let options = crate::particles::block_particle_option::BlockParticleOption::new(
        std::rc::Rc::clone(particle_type),
        state,
    );
    let random = level.get_random().clone();

    let mut i = 0;
    while (i as f32) < count as f32 / 3.0_f32 {
        let x = center.x + next_gaussian(&random) / 2.0;
        let z = center.z + next_gaussian(&random) / 2.0;
        let vx = next_gaussian(&random) * f64::from(0.2_f32);
        let vy = next_gaussian(&random) * f64::from(0.2_f32);
        let vz = next_gaussian(&random) * f64::from(0.2_f32);
        level.add_particle(&options, DVec3::new(x, center.y, z), DVec3::new(vx, vy, vz));
        i += 1;
    }

    let mut i = 0;
    while (i as f32) < count as f32 / 1.5_f32 {
        let x = center.x + 3.5 * f64::from(i).cos() + next_gaussian(&random) / 2.0;
        let z = center.z + 3.5 * f64::from(i).sin() + next_gaussian(&random) / 2.0;
        let vx = next_gaussian(&random) * f64::from(0.05_f32);
        let vy = next_gaussian(&random) * f64::from(0.05_f32);
        let vz = next_gaussian(&random) * f64::from(0.05_f32);
        level.add_particle(&options, DVec3::new(x, center.y, z), DVec3::new(vx, vy, vz));
        i += 1;
    }
}

pub(crate) fn single_block_teleportation_particles(
    level: &mut LevelContext<'_>,
    pos: BlockPos,
    data: u32,
    radii: [i32; 3],
    portal: &SimpleParticleType,
) {
    let to_pos = unpack_difference_in_position(pos, data, radii);
    let random = level.get_random().clone();

    for _ in 0..128 {
        let distance = random.next_double();
        let vx = f64::from((random.next_float() - 0.5_f32) * 0.2_f32);
        let vy = f64::from((random.next_float() - 0.5_f32) * 0.2_f32);
        let vz = f64::from((random.next_float() - 0.5_f32) * 0.2_f32);
        let x = f64::from(to_pos.x)
            + distance * (f64::from(pos.x) - f64::from(to_pos.x))
            + (random.next_double() - 0.5)
            + 0.5;
        let y = f64::from(to_pos.y)
            + distance * (f64::from(pos.y) - f64::from(to_pos.y))
            + random.next_double()
            - 0.5;
        let z = f64::from(to_pos.z)
            + distance * (f64::from(pos.z) - f64::from(to_pos.z))
            + (random.next_double() - 0.5)
            + 0.5;
        level.add_particle(portal, DVec3::new(x, y, z), DVec3::new(vx, vy, vz));
    }
}

fn unpack_difference_in_position(pos: BlockPos, data: u32, radii: [i32; 3]) -> BlockPos {
    let dx = ((data >> 16) & 0xff) as i32 - radii[0];
    let dy = ((data >> 8) & 0xff) as i32 - radii[1];
    let dz = (data & 0xff) as i32 - radii[2];
    BlockPos::new(
        pos.x.wrapping_add(dx),
        pos.y.wrapping_add(dy),
        pos.z.wrapping_add(dz),
    )
}

pub(crate) fn enderman_teleportation_particles(
    level: &mut LevelContext<'_>,
    pos: BlockPos,
    data: u32,
    portal: &SimpleParticleType,
) {
    let dimensions = crate::entity::dimensions::EntityDimensions::of(
        pomme_registry::builtin::EntityKind::Enderman,
    );
    let to_pos = unpack_difference_in_position(pos, data, [127; 3]);
    let random = level.get_random().clone();

    for _ in 0..128 {
        let distance = random.next_double();
        let vx = f64::from((random.next_float() - 0.5_f32) * 0.2_f32);
        let vy = f64::from((random.next_float() - 0.5_f32) * 0.2_f32);
        let vz = f64::from((random.next_float() - 0.5_f32) * 0.2_f32);
        let x = f64::from(to_pos.x)
            + distance * (f64::from(pos.x) - f64::from(to_pos.x))
            + (random.next_double() - 0.5) * f64::from(dimensions.width) * 2.0;
        let y = f64::from(to_pos.y)
            + distance * (f64::from(pos.y) - f64::from(to_pos.y))
            + random.next_double() * f64::from(dimensions.height);
        let z = f64::from(to_pos.z)
            + distance * (f64::from(pos.z) - f64::from(to_pos.z))
            + (random.next_double() - 0.5) * f64::from(dimensions.width) * 2.0;
        level.add_particle(portal, DVec3::new(x, y, z), DVec3::new(vx, vy, vz));
    }
}

pub(crate) fn end_gateway_spawn_particles(
    level: &mut LevelContext<'_>,
    pos: BlockPos,
    explosion_emitter: &SimpleParticleType,
) {
    let center = DVec3::new(
        f64::from(pos.x) + 0.5,
        f64::from(pos.y) + 0.5,
        f64::from(pos.z) + 0.5,
    );
    level.add_always_visible_particle_with_override(explosion_emitter, true, center, DVec3::ZERO);
    // COMPAT: END_GATEWAY_SPAWN/BLOCKS playback (volume 10, no distance delay)
    // is deferred. Preserve its LEVEL pitch draws and unconditional sound seed
    // after particle construction, including when the sound would be muted.
    let random = level.get_random();
    let _pitch = (1.0_f32 + (random.next_float() - random.next_float()) * 0.2_f32) * 0.7_f32;
    let _ = random.next_long();
}

pub(crate) fn dragon_fireball_splash_particles(
    level: &mut LevelContext<'_>,
    pos: BlockPos,
    data: u32,
    dragon_breath: Rc<ParticleType<PowerParticleOption>>,
) {
    let random = level.get_random().clone();
    for _ in 0..200 {
        let distance = random.next_float() * 4.0_f32;
        let angle = random.next_float() * (std::f64::consts::PI * 2.0) as f32;
        let vx = f64::from(mth_sin_entry(angle, 16384.0) * distance);
        let vy = 0.01 + random.next_double() * 0.5;
        let vz = f64::from(mth_sin_entry(angle, 0.0) * distance);
        let options = PowerParticleOption::create(Rc::clone(&dragon_breath), distance);
        let position = DVec3::new(
            f64::from(pos.x) + vx * 0.1,
            f64::from(pos.y) + 0.3,
            f64::from(pos.z) + vz * 0.1,
        );
        level.add_particle(&options, position, DVec3::new(vx, vy, vz));
    }
    if data == 1 {
        // COMPAT: omit DRAGON_FIREBALL_EXPLODE/HOSTILE playback, but preserve
        // LEVEL pitch then seed. Source's BlockPos sound overload centers at
        // +0.5; subsequent sound-instance randomness belongs to its own RNG.
        let _pitch = random.next_float() * 0.1_f32 + 0.9_f32;
        let _ = random.next_long();
    }
}

fn mth_sin_entry(angle: f32, offset: f64) -> f32 {
    // Source Mth selects a quantized table index, then uses this exact f64
    // initializer expression, narrowed to f32. Compute only the selected entry;
    // platform libm and Java Math need not agree in their final bit.
    let index = ((f64::from(angle) * 10430.378350470453 + offset) as i64) & 65535;
    (index as f64 / 10430.378350470453).sin() as f32
}

pub(crate) fn lava_fizz_particles(
    level: &mut LevelContext<'_>,
    pos: BlockPos,
    large_smoke: &SimpleParticleType,
) {
    let random = level.get_random().clone();
    // COMPAT: omit LAVA_EXTINGUISH/BLOCKS playback (volume 0.5, centered at
    // block +0.5, distanceDelay=false), but preserve LEVEL pitch draws then
    // the unconditional ClientLevel.playLocalSound seed before particles.
    let _pitch = 2.6_f32 + (random.next_float() - random.next_float()) * 0.8_f32;
    let _ = random.next_long();

    for _ in 0..8 {
        let x = f64::from(pos.x) + random.next_double();
        let y = f64::from(pos.y) + 1.2;
        let z = f64::from(pos.z) + random.next_double();
        level.add_particle(large_smoke, DVec3::new(x, y, z), DVec3::ZERO);
    }
}

pub(crate) fn redstone_torch_burnout_particles(
    level: &mut LevelContext<'_>,
    pos: BlockPos,
    smoke: &SimpleParticleType,
) {
    let random = level.get_random().clone();
    // COMPAT: omit REDSTONE_TORCH_BURNOUT/BLOCKS playback (volume 0.5,
    // centered at block +0.5 on XYZ, distanceDelay=false), but preserve LEVEL
    // pitch draws then the unconditional ClientLevel.playLocalSound seed.
    let _pitch = 2.6_f32 + (random.next_float() - random.next_float()) * 0.8_f32;
    let _ = random.next_long();

    for _ in 0..5 {
        let x = f64::from(pos.x) + random.next_double() * 0.6 + 0.2;
        let y = f64::from(pos.y) + random.next_double() * 0.6 + 0.2;
        let z = f64::from(pos.z) + random.next_double() * 0.6 + 0.2;
        level.add_particle(smoke, DVec3::new(x, y, z), DVec3::ZERO);
    }
}

pub(crate) fn end_portal_frame_fill_particles(
    level: &mut LevelContext<'_>,
    pos: BlockPos,
    smoke: &SimpleParticleType,
) {
    let random = level.get_random().clone();
    // COMPAT: omit END_PORTAL_FRAME_FILL/BLOCKS playback (volume 1, pitch 1,
    // centered at block +0.5 on XYZ, distanceDelay=false), but preserve the
    // unconditional LEVEL sound seed before particles. No pitch draws.
    let _ = random.next_long();

    for _ in 0..16 {
        let x = f64::from(pos.x) + (5.0 + random.next_double() * 6.0) / 16.0;
        let y = f64::from(pos.y) + 0.8125;
        let z = f64::from(pos.z) + (5.0 + random.next_double() * 6.0) / 16.0;
        level.add_particle(smoke, DVec3::new(x, y, z), DVec3::ZERO);
    }
}
