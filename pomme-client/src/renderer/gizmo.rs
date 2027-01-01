//! Vanilla `Gizmos`: debug shapes built of lines and billboarded text, drawn
//! by `GizmoFeatureRenderer`.

use glam::{DVec3, Vec3};

use crate::renderer::camera::Camera;
use crate::renderer::chunk::block_lighter::LightLevels;
use crate::renderer::pipelines::lines::Line;
use crate::renderer::pipelines::world_text::{
    MAX_WORLD_TEXT_VERTS, WorldTextVertices, push_spans, spans_width,
};
use crate::ui::font::GlyphMap;
use crate::ui::text::{TextSpan, font_spans};

/// `GizmoStyle.DEFAULT_WIDTH`.
pub const DEFAULT_STROKE_WIDTH: f32 = 2.5;

/// `GizmoFeatureRenderer.buildLines`'s view-space depth a line is cut at.
const NEAR_CLIP: f64 = 0.05;

/// One of `DrawableGizmoPrimitives`' lines, in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GizmoLine {
    pub start: DVec3,
    pub end: DVec3,
    /// ARGB.
    pub color: u32,
    pub width: f32,
}

/// A `TextGizmo` centred on `pos` and always on top, `scale` sixteenths of
/// a block to the font pixel.
#[derive(Clone, Debug)]
pub struct GizmoText {
    pub pos: DVec3,
    pub text: String,
    pub scale: f32,
}

/// The frame's gizmos.
#[derive(Debug, Default)]
pub struct Gizmos {
    pub lines: Vec<GizmoLine>,
    pub texts: Vec<GizmoText>,
}

/// `GizmoFeatureRenderer.buildTexts`.
pub fn push_texts(
    verts: &mut WorldTextVertices,
    camera: &Camera,
    anchor: DVec3,
    glyph_map: &GlyphMap,
    texts: &[GizmoText],
) {
    let (right, up) = camera.billboard_axes();
    for text in texts {
        if verts.len() + 128 > MAX_WORLD_TEXT_VERTS {
            break;
        }
        let line = [TextSpan::new(text.text.clone(), [1.0; 4])];
        let spans = font_spans(&line);
        let width = spans_width(&spans, glyph_map);
        let center = (text.pos - anchor).as_vec3();
        let scale = text.scale / 16.0;
        let at = |x: f32, y: f32| center + (right * x - up * y) * scale;
        push_spans(
            &mut verts.see_through,
            glyph_map,
            &spans,
            -width / 2.0,
            &at,
            &|span| span.color,
            LightLevels::FULL_BRIGHT.lane(),
            false,
        );
    }
}

/// `ARGB.colorFromFloat`.
pub fn color_from_float(alpha: f32, red: f32, green: f32, blue: f32) -> u32 {
    let channel = |value: f32| ((value * 255.0).floor() as i32 as u32) & 0xFF;
    channel(alpha) << 24 | channel(red) << 16 | channel(green) << 8 | channel(blue)
}

/// `ARGB.multiply`.
pub fn multiply(lhs: u32, rhs: u32) -> u32 {
    if lhs == u32::MAX {
        return rhs;
    }
    if rhs == u32::MAX {
        return lhs;
    }
    [24, 16, 8, 0].into_iter().fold(0, |color, shift| {
        let channel = ((lhs >> shift) & 0xFF) * ((rhs >> shift) & 0xFF) / 255;
        color | channel << shift
    })
}

/// `CuboidGizmo.emit` for a stroke-only style: the box's twelve edges,
/// the three from `min` tinted red, green and blue when
/// `colored_corner_stroke`.
pub fn cuboid(
    out: &mut Vec<GizmoLine>,
    min: DVec3,
    max: DVec3,
    color: u32,
    colored_corner_stroke: bool,
) {
    let corner = |tint| {
        if colored_corner_stroke {
            multiply(color, tint)
        } else {
            color
        }
    };
    let (x0, y0, z0) = min.into();
    let (x1, y1, z1) = max.into();
    let p = DVec3::new;
    let edges = [
        (p(x0, y0, z0), p(x1, y0, z0), corner(0xFFFF_7777)),
        (p(x0, y0, z0), p(x0, y1, z0), corner(0xFF77_FF77)),
        (p(x0, y0, z0), p(x0, y0, z1), corner(0xFF77_77FF)),
        (p(x1, y0, z0), p(x1, y1, z0), color),
        (p(x1, y1, z0), p(x0, y1, z0), color),
        (p(x0, y1, z0), p(x0, y1, z1), color),
        (p(x0, y1, z1), p(x0, y0, z1), color),
        (p(x0, y0, z1), p(x1, y0, z1), color),
        (p(x1, y0, z1), p(x1, y0, z0), color),
        (p(x0, y1, z1), p(x1, y1, z1), color),
        (p(x1, y0, z1), p(x1, y1, z1), color),
        (p(x1, y1, z0), p(x1, y1, z1), color),
    ];
    out.extend(edges.map(|(start, end, color)| GizmoLine {
        start,
        end,
        color,
        width: DEFAULT_STROKE_WIDTH,
    }));
}

/// `GizmoFeatureRenderer.buildLines` for the opaque group: each line
/// relative to `anchor`, cut where it passes behind the camera at `eye`
/// looking along `forward`, and dropped when wholly behind it.
/// `opaque` picks the lines of full alpha, else the rest, as
/// `DrawableGizmoPrimitives.getGroup` splits them.
pub fn group_lines(
    gizmos: &[GizmoLine],
    opaque: bool,
    eye: DVec3,
    forward: Vec3,
    anchor: DVec3,
) -> Vec<Line> {
    let forward = forward.as_dvec3();
    gizmos
        .iter()
        .filter(|line| (line.color >> 24 == 0xFF) == opaque)
        .filter_map(|line| {
            let mut start = line.start - eye;
            let mut end = line.end - eye;
            let start_depth = start.dot(forward);
            let end_depth = end.dot(forward);
            let start_behind = start_depth < NEAR_CLIP;
            let end_behind = end_depth < NEAR_CLIP;
            if start_behind && end_behind {
                return None;
            }
            if start_behind || end_behind {
                let denom = end_depth - start_depth;
                if denom.abs() < 1.0e-9 {
                    return None;
                }
                let cut = start.lerp(end, ((NEAR_CLIP - start_depth) / denom).clamp(0.0, 1.0));
                if start_behind {
                    start = cut;
                } else {
                    end = cut;
                }
            }
            let offset = eye - anchor;
            Some(Line::new(
                (start + offset).as_vec3(),
                (end + offset).as_vec3(),
                line.color,
                line.width,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_match_argb() {
        assert_eq!(color_from_float(1.0, 0.9, 0.9, 0.9), 0xFFE5_E5E5);
        assert_eq!(multiply(0xFFE5_E5E5, 0xFFFF_7777), 0xFFE5_6A6A);
        assert_eq!(multiply(u32::MAX, 0x1234_5678), 0x1234_5678);
    }

    #[test]
    fn a_cuboid_tints_the_edges_from_its_first_corner() {
        let mut lines = Vec::new();
        cuboid(&mut lines, DVec3::ZERO, DVec3::ONE, 0xFFE5_E5E5, true);
        assert_eq!(lines.len(), 12);
        assert_eq!(lines[0].color, 0xFFE5_6A6A);
        assert!(lines[3..].iter().all(|line| line.color == 0xFFE5_E5E5));
    }

    #[test]
    fn lines_behind_the_camera_are_cut_or_dropped() {
        let line = |z0, z1| GizmoLine {
            start: DVec3::new(0.0, 0.0, z0),
            end: DVec3::new(0.0, 0.0, z1),
            color: 0xFFFF_FFFF,
            width: DEFAULT_STROKE_WIDTH,
        };
        let forward = Vec3::Z;
        let gizmos = [line(-2.0, -1.0), line(-1.0, 3.0)];
        let lines = group_lines(&gizmos, true, DVec3::ZERO, forward, DVec3::ZERO);
        assert_eq!(lines.len(), 1);
        assert!((lines[0].start()[2] - NEAR_CLIP as f32).abs() < 1.0e-6);
        assert_eq!(lines[0].end()[2], 3.0);
    }
}
