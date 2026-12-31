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
use crate::graphics::{rect_polygon_pt, TextRenderingMode};
use crate::text::actual_text_span;
use crate::text_boxes::{FALLBACK_ASCENT_EM, FALLBACK_DESCENT_EM};
use crate::units::CSS_PX_TO_PT;
use crate::{Op, Pt};

/// Maps layout coordinates (origin top left, y down) to PDF points (origin bottom left, y up).
#[derive(Debug, Clone, Copy)]
pub(crate) struct CoordTransform {
    /// Full page height in PDF points, for the y flip.
    pub page_height: f32,
    /// Left margin in PDF points.
    pub margin_left: f32,
    /// Top margin in PDF points.
    pub margin_top: f32,
    /// PDF points per layout unit: `CSS_PX_TO_PT` for CSS pixels, 1 for layouts in points.
    pub scale: f32,
    /// Layout origin added before scaling, in layout units (for example a box's top left).
    pub origin_x: f32,
    /// Layout origin added before scaling, in layout units.
    pub origin_y: f32,
}

impl CoordTransform {
    /// A transform for CSS layout pixels with the given page height and margins.
    pub(crate) fn new(page_height: f32, margin_left: f32, margin_top: f32) -> Self {
        Self {
            page_height,
            margin_left,
            margin_top,
            scale: CSS_PX_TO_PT,
            origin_x: 0.0,
            origin_y: 0.0,
        }
    }

    /// The same transform with a layout-box origin that is added to every coordinate.
    pub(crate) fn with_origin(self, origin_x: f32, origin_y: f32) -> Self {
        Self {
            origin_x,
            origin_y,
            ..self
        }
    }

    /// Transform X coordinate from layout space to PDF points.
    #[inline]
    pub(crate) fn x(&self, layout_x: f32) -> f32 {
        (self.origin_x + layout_x) * self.scale + self.margin_left
    }

    /// Transform Y coordinate from layout space to PDF points.
    #[inline]
    pub(crate) fn y(&self, layout_y: f32) -> f32 {
        self.page_height - (self.origin_y + layout_y) * self.scale - self.margin_top
    }

    /// Transform the top edge of a rectangle to the PDF y of its bottom edge.
    #[inline]
    pub(crate) fn rect_y(&self, layout_y: f32, height: f32) -> f32 {
        self.page_height - (self.origin_y + layout_y + height) * self.scale - self.margin_top
    }

    /// Convert a layout dimension (width, height, font size) to PDF points.
    #[inline]
    pub(crate) fn dim(&self, value: f32) -> f32 {
        value * self.scale
    }
}

/// Emits the glyph runs of `layout` into `ops`.
///
/// `apply_alpha` is called after `q` and `SetFillColor` for a colour with alpha below 255: for
/// alpha 0 it should make text invisible, and for partial alpha it can load an ExtGState when
/// `supports_partial_alpha` is true. Without partial-alpha support, translucent inline
/// backgrounds are skipped rather than drawn opaque.
pub(crate) fn emit_glyph_runs<T: ParsedFontTrait + 'static>(
    ops: &mut Vec<Op>,
    layout: &UnifiedLayout,
    loaded_fonts: &LoadedFonts<T>,
    transform: CoordTransform,
    supports_partial_alpha: bool,
    apply_alpha: &mut dyn FnMut(&mut Vec<Op>, &ColorU),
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
        if bg_color.a == 0 || (bg_color.a < 255 && !supports_partial_alpha) {
            continue;
        }
        let (Some(first), Some(last)) = (run.glyphs.first(), run.glyphs.last()) else {
            continue;
        };
        let ascent = run.font_size_px * FALLBACK_ASCENT_EM;
        let descent = run.font_size_px * -FALLBACK_DESCENT_EM;
        let start_x = first.position.x;
        let end_x = last.position.x + last.advance;
        let baseline_y = first.position.y;
        let top_y = baseline_y - ascent;
        let width = end_x - start_x;
        let height = ascent + descent;
        let x = transform.x(start_x);
        let y = transform.y(top_y + height);
        let polygon = rect_polygon_pt(
            x,
            y,
            transform.dim(width),
            transform.dim(height),
        );

        ops.push(Op::SaveGraphicsState);
        ops.push(Op::SetFillColor {
            col: coloru_to_color(&bg_color),
        });
        if bg_color.a < 255 {
            apply_alpha(ops, &bg_color);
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
            apply_alpha(ops, &run.color);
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
                pt: Pt(transform.dim(run.font_size_px * SYNTHETIC_BOLD_STROKE_EM)),
            });
            ops.push(Op::SetTextRenderingMode {
                mode: TextRenderingMode::FillStroke,
            });
        }

        ops.push(Op::SetFont {
            font: crate::font::layout_font_handle(run.font_hash),
            size: Pt(transform.dim(run.font_size_px)),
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
            ops.push(Op::SetTextMatrix {
                matrix: crate::matrix::TextMatrix::Raw([
                    1.0,
                    0.0,
                    0.0,
                    1.0,
                    transform.x(glyph.position.x),
                    transform.y(glyph.position.y),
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
