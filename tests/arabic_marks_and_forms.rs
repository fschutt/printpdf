#![cfg(feature = "html")]
//! Arabic with harakat, end to end: HTML -> shaped glyphs -> PDF ops, in a font
//! that splits dots off its letters and stacks marks on marks (Noto Sans
//! Arabic), the way the web demo gets it: the font handed in like an uploaded
//! one, no system fonts.
//!
//! The letters took their contextual forms already; the marks did not stack:
//! "اللَّهِ" spells the second lam's marks fatha, shadda (the canonical order),
//! and azul-layout handed them to the shaper in that order, so the fatha sat
//! on the lam and the shadda over it. HarfBuzz, Chrome and allsorts' own
//! `Font::map_glyphs` first move the shadda before the other marks (allsorts'
//! `preprocess_text`), which azul-layout did not call. Fixed in azul-layout
//! (it preprocesses the text before shaping); this test needs an azul-layout
//! with that fix.
//!
//! Font: `tests/assets/fonts/arabic/NotoSansArabic-Sample.ttf`, Noto Sans
//! Arabic Regular 2.013 (OFL, licence next to it), subset with
//!
//! ```text
//! pyftsubset NotoSansArabic-Regular.ttf --layout-features='*' --no-hinting \
//!   --unicodes=U+0020,U+0627,U+0628,U+062D,U+0631,U+0639,U+0642,U+0644,U+0645,U+0647,U+0629,U+064A,U+064E,U+0650,U+0651
//! ```

use std::collections::BTreeMap;

use printpdf::*;

const FONT: &[u8] = include_bytes!("assets/fonts/arabic/NotoSansArabic-Sample.ttf");
const FONT_FILE: &str = "NotoSansArabic-Sample.ttf";

/// The glyphs of page 1 drawn in the external font: (x, y, gid), PDF space.
fn shape(text: &str) -> Vec<(f32, f32, u16)> {
    let html = format!(
        r#"<html><body style="font-family: 'Noto Sans Arabic'; font-size: 100px; margin: 20px">
        <p dir="rtl">{text}</p></body></html>"#
    );
    let mut fonts = BTreeMap::new();
    fonts.insert(FONT_FILE.to_string(), Base64OrRaw::Raw(FONT.to_vec()));
    let mut raw = BTreeMap::new();
    raw.insert(FONT_FILE.to_string(), FONT.to_vec());
    // No system fonts: the web demo has none.
    let pool = printpdf::html::build_font_pool(&raw, Some(&[]));
    let doc = PdfDocument::from_html_with_cache(
        &html,
        &BTreeMap::new(),
        &fonts,
        &GeneratePdfOptions::default(),
        &mut Vec::new(),
        Some(pool),
    )
    .expect("from_html");
    let mut out = Vec::new();
    let mut origin = (0.0, 0.0);
    let mut external = false;
    for op in &doc.pages[0].ops {
        match op {
            Op::SetFont { font, .. } => external = matches!(font, PdfFontHandle::External(_)),
            Op::SetTextMatrix { matrix } => {
                let m = matrix.as_array();
                origin = (m[4], m[5]);
            }
            Op::ShowText { items } if external => {
                for item in items {
                    if let TextItem::GlyphIds(glyphs) = item {
                        out.extend(glyphs.iter().map(|g| (origin.0, origin.1, g.gid)));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The glyphs that are not marks (dots, harakat), left to right on the page.
fn letters_left_to_right(glyphs: &[(f32, f32, u16)], marks: &[u16]) -> Vec<u16> {
    let mut letters: Vec<_> = glyphs.iter().filter(|g| !marks.contains(&g.2)).collect();
    letters.sort_by(|a, b| a.0.total_cmp(&b.0));
    letters.iter().map(|g| g.2).collect()
}

/// The dots the font splits off beh and qaf, and the harakat.
const MARKS: [u16; 5] = [47, 48, 50, 52, 53];

/// "Cairo" and "hello world": every letter in its contextual form, right to
/// left, as HarfBuzz draws them (`hb-shape --direction=rtl`, marks left out).
#[test]
fn letters_take_their_contextual_forms_right_to_left() {
    assert_eq!(
        letters_left_to_right(&shape("القاهرة"), &MARKS),
        [42, 17, 41, 3, 22, 30, 2],
        "teh-marbuta, reh.fina, heh.init, alef.fina, qaf.medi, lam.init, alef"
    );
    assert_eq!(
        letters_left_to_right(&shape("مرحبا بالعالم"), &MARKS),
        [35, 30, 3, 20, 30, 3, 10, 1, 3, 8, 15, 17, 37]
    );
    // The isolated (cmap) forms of the joining letters never appear.
    let all: Vec<u16> = shape("مرحبا بالعالم القاهرة").iter().map(|g| g.2).collect();
    for (letter, isolated) in [('ب', 54), ('ح', 12), ('ر', 16), ('ع', 18), ('ق', 55), ('ل', 26), ('م', 32), ('ه', 38)] {
        assert!(!all.contains(&isolated), "{letter} is drawn isolated ({isolated}): {all:?}");
    }
}

/// "اللَّهِ" (fatha before shadda in the text): the shadda sits on the lam
/// and the fatha ABOVE it, 200 font units higher (HarfBuzz: shadda at y 256,
/// fatha at y 456; at 100px = 75pt, 15pt apart).
#[test]
fn a_fatha_written_before_a_shadda_stacks_on_the_shadda() {
    let glyphs = shape("\u{0627}\u{0644}\u{0644}\u{064E}\u{0651}\u{0647}\u{0650}");
    let y = |gid: u16| {
        glyphs
            .iter()
            .find(|g| g.2 == gid)
            .unwrap_or_else(|| panic!("glyph {gid} is drawn: {glyphs:?}"))
            .1
    };
    let (shadda, fatha) = (y(50), y(52));
    assert!(
        (fatha - shadda - 15.0).abs() < 0.5,
        "the fatha is 15pt above the shadda, not {} (shadda y {shadda}, fatha y {fatha})",
        fatha - shadda
    );
}
