//! Shared emission of azul [`UnifiedLayout`] glyph runs as PDF operations.
//!
//! Both [`crate::shape::layout_to_ops`] (a layout in points) and the HTML bridge (a layout in
//! CSS pixels, inside a page with margins) turn their runs into the same sequence of PDF ops.
//! The coordinate mapping, backgrounds, `/ActualText` spans, translucent runs and synthetic
//! bold are handled here; the caller supplies the affine placement and how alpha is applied to
//! its document resources.

use azul_css::props::basic::ColorU;
use azul_layout::text3::{
    cache::{LoadedFonts, ParsedFontTrait, UnifiedLayout},
    glyphs::{get_glyph_runs_pdf, SYNTHETIC_BOLD_STROKE_EM},
};

use crate::color::coloru_to_color;
use crate::graphics::{LinePoint, PaintMode, Point, Polygon, PolygonRing, TextRenderingMode, WindingOrder};
use crate::text::actual_text_span;
use crate::text_boxes::{FALLBACK_ASCENT_EM, FALLBACK_DESCENT_EM};
use crate::{Op, Pt};

/// Maps layout coordinates (origin top left, y down) to PDF points (origin bottom left, y up).
#[derive(Debug, Clone, Copy)]
pub(crate) struct GlyphGeometry {
    /// X origin of the layout box in layout units.
    pub bounds_x: f32,
    /// Y origin of the layout box in layout units.
    pub bounds_y: f32,
    /// Layout units per PDF point (1 for layouts already in points, 72/96 for CSS pixels).
    pub scale: f32,
    /// Page height in PDF points, for the y flip.
    pub page_height: f32,
    /// Left page margin in PDF points.
    pub margin_left: f32,
    /// Top page margin in PDF points.
    pub margin_top: f32,
}

impl GlyphGeometry {
    /// The PDF x coordinate of an absolute layout x coordinate.
    #[inline]
    pub(crate) fn x(&self, layout_x: f32) -> f32 {
        layout_x * self.scale + self.margin_left
    }

    /// The PDF y coordinate of an absolute layout y coordinate.
    #[inline]
    pub(crate) fn y(&self, layout_y: f32) -> f32 {
        self.page_height - layout_y * self.scale - self.margin_top
    }

    /// A layout length in PDF points.
    #[inline]
    pub(crate) fn dim(&self, layout_length: f32) -> f32 {
        layout_length * self.scale
    }
}

/// Applies the alpha of a run or background to the graphics state opened by the emitter.
pub(crate) trait GlyphRunPaint {
    /// Called after `q` and `SetFillColor` for a colour with alpha below 255. For alpha 0 the
    /// implementation should make text invisible; partial alpha needs an ExtGState resource.
    fn apply_alpha(&mut self, ops: &mut Vec<Op>, color: &ColorU);
}

/// A rectangle in PDF points as a filled polygon (used for inline backgrounds).
fn rect_polygon(x: f32, y: f32, width: f32, height: f32) -> Polygon {
    let point = |px: f32, py: f32| LinePoint {
        p: Point::new(crate::Mm::from(Pt(px)), crate::Mm::from(Pt(py))),
        bezier: false,
    };
    Polygon {
        rings: vec![PolygonRing {
            points: vec![
                point(x, y),
                point(x + width, y),
                point(x + width, y + height),
                point(x, y + height),
            ],
        }],
        mode: PaintMode::Fill,
        winding_order: WindingOrder::NonZero,
    }
}

/// Emits the glyph runs of `layout` into `ops`.
pub(crate) fn emit_glyph_runs<T: ParsedFontTrait + 'static>(
    ops: &mut Vec<Op>,
    layout: &UnifiedLayout,
    loaded_fonts: &LoadedFonts<T>,
    geometry: GlyphGeometry,
    paint: &mut dyn GlyphRunPaint,
) {
    let glyph_runs = get_glyph_runs_pdf(layout, loaded_fonts);
    if glyph_runs.is_empty() {
        return;
    }

    // Backgrounds first, so a background never covers the text of an earlier run.
    for run in &glyph_runs {
        if run.glyphs.is_empty() {
            continue;
        }
        let Some(bg_color) = run.background_color else {
            continue;
        };
        if bg_color.a == 0 {
            continue;
        }
        let (Some(first), Some(last)) = (run.glyphs.first(), run.glyphs.last()) else {
            continue;
        };
        let ascent = run.font_size_px * FALLBACK_ASCENT_EM;
        let descent = run.font_size_px * -FALLBACK_DESCENT_EM;
        let start_x = geometry.bounds_x + first.position.x;
        let end_x = geometry.bounds_x + last.position.x + last.advance;
        let baseline_y = geometry.bounds_y + first.position.y;
        let top_y = baseline_y - ascent;
        let width = end_x - start_x;
        let height = ascent + descent;
        let x = geometry.x(start_x);
        let y = geometry.y(top_y + height);
        let polygon = rect_polygon(x, y, geometry.dim(width), geometry.dim(height));

        ops.push(Op::SaveGraphicsState);
        ops.push(Op::SetFillColor {
            col: coloru_to_color(&bg_color),
        });
        if bg_color.a < 255 {
            paint.apply_alpha(ops, &bg_color);
        }
        ops.push(Op::DrawPolygon { polygon });
        ops.push(Op::RestoreGraphicsState);
    }

    let mut current_color: Option<ColorU> = None;

    for run in glyph_runs.iter() {
        if run.glyphs.is_empty() {
            continue;
        }

        let translucent = run.color.a < 255;
        if translucent {
            ops.push(Op::SaveGraphicsState);
            ops.push(Op::SetFillColor {
                col: coloru_to_color(&run.color),
            });
            paint.apply_alpha(ops, &run.color);
            current_color = None;
        } else if current_color != Some(run.color) {
            ops.push(Op::SetFillColor {
                col: coloru_to_color(&run.color),
            });
            current_color = Some(run.color);
        }

        // Bold asked of a face with no bold cut is drawn thickened, filled and stroked. A
        // transparent run stays invisible.
        let bold = run.synthetic_bold && run.color.a != 0;
        let bold_scope = bold && !translucent;
        if bold_scope {
            ops.push(Op::SaveGraphicsState);
        }
        if bold {
            ops.push(Op::SetOutlineColor {
                col: coloru_to_color(&run.color),
            });
            ops.push(Op::SetOutlineThickness {
                pt: Pt(geometry.dim(run.font_size_px * SYNTHETIC_BOLD_STROKE_EM)),
            });
            ops.push(Op::SetTextRenderingMode {
                mode: TextRenderingMode::FillStroke,
            });
        }

        ops.push(Op::SetFont {
            font: crate::font::layout_font_handle(run.font_hash),
            size: Pt(geometry.dim(run.font_size_px)),
        });
        ops.push(Op::StartTextSection);

        // `/ActualText` gives copy, paste and accessibility the real string instead of one word
        // per glyph matrix.
        let run_text: String = run
            .glyphs
            .iter()
            .map(|g| g.unicode_codepoint.as_str())
            .collect();
        let wrapped = !run_text.is_empty();
        if wrapped {
            ops.push(actual_text_span(&run_text));
        }

        for glyph in &run.glyphs {
            let layout_x = geometry.bounds_x + glyph.position.x;
            let layout_y = geometry.bounds_y + glyph.position.y;
            ops.push(Op::SetTextMatrix {
                matrix: crate::matrix::TextMatrix::Raw([
                    1.0,
                    0.0,
                    0.0,
                    1.0,
                    geometry.x(layout_x),
                    geometry.y(layout_y),
                ]),
            });
            ops.push(Op::ShowText {
                items: vec![crate::text::TextItem::GlyphIds(vec![crate::text::Codepoint {
                    gid: glyph.glyph_id,
                    offset: 0.0,
                    cid: Some(glyph.unicode_codepoint.clone()),
                }])],
            });
        }

        if wrapped {
            ops.push(Op::EndMarkedContent);
        }
        ops.push(Op::EndTextSection);
        if bold_scope {
            ops.push(Op::RestoreGraphicsState);
        }
        if translucent {
            ops.push(Op::RestoreGraphicsState);
        }
    }
}
