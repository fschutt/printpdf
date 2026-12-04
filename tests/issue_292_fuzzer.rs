#![cfg(feature = "text_layout")]
//! The crashes of issue #292 that run in this crate without a huge allocation: arithmetic on
//! sizes and units, glyph-id widths at `u16::MAX`, and images that claim an absurd size. Each
//! must return a value, not panic (an overflow check panics in debug and in tests built with
//! `overflow-checks`).

use printpdf::*;

const FONT: &[u8] = include_bytes!("assets/variable-fonts/RedHatMono-VariableFont_wght.ttf");

fn font() -> ParsedFont {
    ParsedFont::from_bytes(FONT, 0, &mut Vec::new()).expect("fixture font parses")
}

#[test]
fn px_arithmetic_saturates() {
    assert_eq!(Px(0) - Px(1), Px(0));
    assert_eq!(Px(usize::MAX) + Px(1), Px(usize::MAX));
}

#[test]
fn nan_units_are_equal_to_themselves() {
    let mm = Mm(f32::NAN);
    assert!(mm == mm, "Eq must be reflexive");
    let pt = Px(0).into_pt(0.0);
    assert!(pt == pt, "Eq must be reflexive");
    let px = Px(0) - Pt::default().into_px(0.0);
    assert!(px.into_pt(0.0) == px.into_pt(0.0));
}

#[test]
fn widths_of_glyph_ids_at_the_end_of_the_range() {
    let font = font();
    let _ = get_normalized_widths_ttf(&font, &[(u16::MAX, String::new()), (0, String::new())]);
    let _ = get_normalized_widths_codes(&font, &[(u16::MAX, 0), (0, 0)]);
}

#[cfg(feature = "images")]
#[test]
fn images_with_an_impossible_size_do_not_overflow() {
    let mut huge = RawImage::empty(1_000_000_000_000_000_000, 10_000, RawImageFormat::R8);
    let err = huge
        .optimize(&ImageOptimizationOptions::default())
        .expect_err("an image with 10^22 pixels is refused");
    assert!(err.contains("maximum side"), "{err}");

    let mut tall = RawImage::empty(0, 1_000_000_000_000_000_000, RawImageFormat::R16);
    let options = ImageOptimizationOptions {
        dither_greyscale: Some(true),
        ..Default::default()
    };
    let err = tall
        .optimize(&options)
        .expect_err("an image with 10^18 rows is refused");
    assert!(err.contains("maximum side"), "{err}");

    // A width of 0 used to skip the buffer-length check and loop over every row.
    let mut zero_width = RawImage::empty(0, 1_000_000_000_000_000_000, RawImageFormat::R8);
    let err = zero_width
        .apply_dithering()
        .expect_err("dithering a 0 x 10^18 image is refused");
    assert!(err.contains("maximum side"), "{err}");
}

#[cfg(feature = "svg")]
#[test]
fn svg_filters_with_a_huge_region_are_an_error() {
    // From issue #292. svg2pdf rasterizes a filtered group into a pixmap of its layer bounding
    // box, so these asked for 73 GB, 2.3 TB and 1.7 TB respectively.
    let svgs = [
        "<svg xmlns=\"http://www.w3.org/2000/svg\" wiht=\" 41\"><defs><linearGradient id=\"g\"></linearGradient><filter id=\"f\"><feGaussianBlur stdDon=\"2\"/></filter></defs><text x=\"0\">Hew 😀</text><g ma=\"my\" filter=\"url(#f)\"><g transform=\"rotate(155) scale(151) translate(0 -1)\" h=\"url(#c)\"><circle cx=\"NaN1\" r=\"187\" fil=\"0.0\"/>#c)\"></g></g></svg>",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" h=\"1\"><defs><filter id=\"f\"><feGaussianBlur sion=\"2\"/></filter></defs><g mask=\"urply\" filter=\"url(#f)\"><text > 😀</text><polyline points=\"181,108 31,1e9\" s=\"0)\"/>\">></g></svg>",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" x=\"0\"><defs>><filter id=\"f\"><feGaussianBlur /></filter></defs><g mask=\"ly\" filter=\"url(#f)\"><g mask=\"urlf)\"><path d=\"M82 1e9 L131 2 d\"/><text>He😀</text></g></g></svg>",
    ];
    for svg in svgs {
        let mut warnings = Vec::new();
        let err = Svg::parse(svg, &mut warnings).expect_err("a huge filter region is refused");
        assert!(err.contains("filter region"), "{err}");
    }
}
