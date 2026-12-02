//! Text displays: vanilla `DisplayRenderer.TextDisplayRenderer.submitInner`,
//! the text wrapped to its line width, centred over its background.

use glam::{Mat4, Vec3};

use crate::entity::display::Align;
use crate::renderer::chunk::block_lighter::LightLevels;
use crate::renderer::pipelines::world_text::{
    WorldTextVertices, push_quad, push_spans, spans_advance, spans_width,
};
use crate::ui::font::GlyphMap;
use crate::ui::text::{TextSpan, font_spans};

/// `Font.lineHeight` plus `submitInner`'s one-pixel line spacing.
const LINE_HEIGHT: f32 = 10.0;

/// `Font.SHADOW_DEPTH`: the text sits this far over its shadow.
const SHADOW_DEPTH: f32 = 0.03;

/// `Font.prepareBackground`'s depth, behind the text.
const BACKGROUND_DEPTH: f32 = -0.01;

/// A text display to draw.
#[derive(Clone, Debug)]
pub struct TextDisplayRenderInfo {
    /// The display's pose, anchor-relative, up to `submitInner`.
    pub pose: Mat4,
    pub spans: Vec<TextSpan>,
    pub line_width: f32,
    pub align: Align,
    pub shadow: bool,
    pub see_through: bool,
    /// `textOpacity`, as the text's alpha.
    pub opacity: u8,
    /// ARGB, 0 for none.
    pub background: u32,
    pub light: LightLevels,
}

type Measure<'a> = &'a dyn Fn(&[TextSpan]) -> f32;

/// `TextDisplayRenderer.splitLines`: the text wrapped to `line_width`, each
/// line with its width, and the widest; empty text has no lines.
fn split_lines(
    spans: &[TextSpan],
    line_width: f32,
    advance: Measure<'_>,
    width: Measure<'_>,
) -> (Vec<(Vec<TextSpan>, f32)>, f32) {
    if spans.iter().all(|span| span.text.is_empty()) {
        return (Vec::new(), 0.0);
    }
    let lines: Vec<_> = crate::ui::chat::wrap_spans(spans, line_width, advance)
        .into_iter()
        .map(|line| {
            let w = width(&line);
            (line, w)
        })
        .collect();
    let widest = lines.iter().map(|(_, w)| *w).fold(0.0, f32::max);
    (lines, widest)
}

/// The displays' text and backgrounds; `camera` is anchor-relative.
// TODO: vanilla caches the split lines (`TextDisplay.cacheDisplay`) until
// the text render state changes; these are split every frame.
// TODO: the depth-tested pass lacks `TEXT_POLYGON_OFFSET`'s depth write and
// bias, and the distance sort of translucent submits.
pub fn push_text_displays(
    verts: &mut WorldTextVertices,
    camera: Vec3,
    glyph_map: &GlyphMap,
    displays: &[TextDisplayRenderInfo],
) {
    let advance = |spans: &[TextSpan]| spans_advance(spans, glyph_map);
    let measure = |spans: &[TextSpan]| spans_width(spans, glyph_map);
    for display in displays {
        let spans = font_spans(&display.spans);
        let (lines, width) = split_lines(&spans, display.line_width, &advance, &measure);
        let height = lines.len() as f32 * LINE_HEIGHT - 1.0;
        let pose = display.pose
            * Mat4::from_rotation_y(std::f32::consts::PI)
            * Mat4::from_scale(Vec3::splat(-0.025))
            * Mat4::from_translation(Vec3::new(1.0 - width / 2.0, -height, 0.0));
        // The text render types cull back faces, by the winding of the
        // plane its x and y axes span.
        let facing = pose
            .transform_vector3(Vec3::Y)
            .cross(pose.transform_vector3(Vec3::X));
        if facing.dot(camera - pose.transform_point3(Vec3::ZERO)) <= 0.0 {
            continue;
        }
        let at = |z: f32| move |x: f32, y: f32| pose.transform_point3(Vec3::new(x, y, z));
        let list = if display.see_through {
            &mut verts.see_through
        } else {
            &mut verts.depth_tested
        };
        let light = display.light.lane();
        if display.background != 0 {
            let argb = display.background;
            let channel = |shift: u32| ((argb >> shift) & 0xFF) as f32 / 255.0;
            let corner = at(BACKGROUND_DEPTH);
            push_quad(
                list,
                [
                    corner(-1.0, -1.0),
                    corner(width, -1.0),
                    corner(width, height),
                    corner(-1.0, height),
                ],
                [0.0; 4],
                0.0,
                -1.0,
                [channel(16), channel(8), channel(0), channel(24)],
                light,
            );
        }
        let alpha = f32::from(display.opacity) / 255.0;
        let color = |span: &TextSpan| [span.color[0], span.color[1], span.color[2], alpha];
        // `ARGB.scaleRGB(color, 0.25)`.
        // TODO: a span's own `shadow_color` (`getShadowColor`), drawn even
        // without the shadow flag.
        let shadow = |span: &TextSpan| {
            let [r, g, b, a] = color(span);
            [r * 0.25, g * 0.25, b * 0.25, a]
        };
        for (i, (line, line_w)) in lines.iter().enumerate() {
            let x = match display.align {
                Align::Left => 0.0,
                Align::Right => width - line_w,
                Align::Center => width / 2.0 - line_w / 2.0,
            };
            let y = i as f32 * LINE_HEIGHT;
            let line_at = |z: f32| {
                let at = at(z);
                move |lx: f32, ly: f32| at(lx, ly + y)
            };
            let text_z = if display.shadow {
                push_spans(
                    list,
                    glyph_map,
                    line,
                    x,
                    &line_at(0.0),
                    &shadow,
                    light,
                    true,
                );
                SHADOW_DEPTH
            } else {
                0.0
            };
            push_spans(
                list,
                glyph_map,
                line,
                x,
                &line_at(text_z),
                &color,
                light,
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(text: &str) -> TextSpan {
        TextSpan::new(text.into(), [1.0; 4])
    }

    /// Text wraps to the line width, each line measured; empty text has no
    /// lines, so no background.
    #[test]
    fn lines_wrap_to_the_line_width() {
        let width = |spans: &[TextSpan]| -> f32 {
            spans
                .iter()
                .map(|s| s.text.chars().count() as f32 * 6.0)
                .sum()
        };
        let (lines, widest) = split_lines(&[span("aaa bb")], 20.0, &width, &width);
        let texts: Vec<_> = lines
            .iter()
            .map(|(l, w)| (l[0].text.as_str(), *w))
            .collect();
        assert_eq!(texts, [("aaa", 18.0), ("bb", 12.0)]);
        assert_eq!(widest, 18.0);
        assert!(split_lines(&[span("")], 20.0, &width, &width).0.is_empty());
    }
}
