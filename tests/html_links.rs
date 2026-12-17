#![cfg(feature = "html")]
//! `<a href>` in HTML becomes a clickable link in the PDF.
//!
//! azul's paged layout puts a `Hyperlink` item into the display list for the area of every
//! link (one per line of a link that wraps, cut at the page break by the slicer), and a
//! `LinkTarget` item where an element begins that a `#id` link points at. The bridge turns
//! the first into an `Op::LinkAnnotation` on the page the area landed on, and `from_html`
//! turns a link to `#id` into a jump to the page of that element. Before, the `href` was
//! dropped: the display list had no link items at all.
//!
//! Each link is drawn in a colour of its own, so the glyphs of a link are found on the page
//! by their fill colour, and its areas are checked against them: every glyph of the link
//! lies in one of its areas, every area holds glyphs of the link, and the areas sit on the
//! lines the glyphs are on.

use std::collections::BTreeMap;

use printpdf::*;

const BLUE: (f32, f32, f32) = (0.0, 0.0, 1.0);
const RED: (f32, f32, f32) = (1.0, 0.0, 0.0);
const GREEN: (f32, f32, f32) = (0.0, 0.5019608, 0.0);

/// Room for rounding between the layout (CSS px) and the page (pt).
const EPS: f32 = 0.5;

fn render(html: &str, options: &GeneratePdfOptions) -> (PdfDocument, Vec<PdfWarnMsg>) {
    let mut warnings = Vec::new();
    let doc = PdfDocument::from_html(
        html,
        &BTreeMap::new(),
        &BTreeMap::new(),
        options,
        &mut warnings,
    )
    .unwrap_or_else(|e| panic!("from_html failed: {e}"));
    (doc, warnings)
}

fn a4() -> GeneratePdfOptions {
    GeneratePdfOptions {
        page_width: Some(210.0),
        page_height: Some(297.0),
        margin_top: Some(20.0),
        margin_right: Some(20.0),
        margin_bottom: Some(20.0),
        margin_left: Some(20.0),
        ..Default::default()
    }
}

#[derive(Debug, Clone, Copy)]
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Area {
    fn holds(&self, (gx, gy): (f32, f32)) -> bool {
        gx >= self.x - EPS
            && gx <= self.x + self.w + EPS
            && gy >= self.y - EPS
            && gy <= self.y + self.h + EPS
    }
}

/// The link annotations of a page: their area and what they do.
fn links(page: &PdfPage) -> Vec<(Area, Actions)> {
    page.ops
        .iter()
        .filter_map(|op| match op {
            Op::LinkAnnotation { link } => Some((
                Area {
                    x: link.rect.x.0,
                    y: link.rect.y.0,
                    w: link.rect.width.0,
                    h: link.rect.height.0,
                },
                link.actions.clone(),
            )),
            _ => None,
        })
        .collect()
}

/// The areas of the links to `uri` on a page.
fn areas_of(page: &PdfPage, uri: &str) -> Vec<Area> {
    links(page)
        .into_iter()
        .filter(|(_, a)| matches!(a, Actions::Uri(u) if u == uri))
        .map(|(area, _)| area)
        .collect()
}

/// The baseline origins of the glyphs a page draws in `colour`, in op order.
fn glyphs_in(page: &PdfPage, colour: (f32, f32, f32)) -> Vec<(f32, f32)> {
    let close = |a: f32, b: f32| (a - b).abs() < 0.01;
    let mut fill = None;
    let mut at = None;
    let mut out = Vec::new();
    for op in &page.ops {
        match op {
            Op::SetFillColor { col: Color::Rgb(c) } => fill = Some((c.r, c.g, c.b)),
            Op::SetFillColor { .. } => fill = None,
            Op::SetTextMatrix {
                matrix: TextMatrix::Raw(m),
            } => at = Some((m[4], m[5])),
            Op::ShowText { .. } => {
                if let (Some((r, g, b)), Some(origin)) = (fill, at) {
                    if close(r, colour.0) && close(g, colour.1) && close(b, colour.2) {
                        out.push(origin);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The baselines of `glyphs`, top to bottom.
fn baselines(glyphs: &[(f32, f32)]) -> Vec<f32> {
    let mut ys: Vec<f32> = Vec::new();
    for &(_, y) in glyphs {
        if !ys.iter().any(|b| (b - y).abs() < EPS) {
            ys.push(y);
        }
    }
    ys.sort_by(|a, b| b.partial_cmp(a).unwrap());
    ys
}

/// Every glyph of the link is in one of its areas, every area holds glyphs of the link and
/// sits on their line, and an area is about as tall as the text (`font_pt`).
fn assert_areas_cover(areas: &[Area], glyphs: &[(f32, f32)], font_pt: f32, what: &str) {
    assert!(
        !glyphs.is_empty(),
        "{what}: the link's glyphs were not found on the page"
    );
    for &g in glyphs {
        assert!(
            areas.iter().any(|a| a.holds(g)),
            "{what}: the glyph at {g:?} lies in no link area of {areas:?}"
        );
    }
    for a in areas {
        let inside: Vec<_> = glyphs.iter().copied().filter(|g| a.holds(*g)).collect();
        assert!(
            !inside.is_empty(),
            "{what}: the area {a:?} holds no glyph of the link"
        );
        // One line per area: the glyphs in it share one baseline.
        assert_eq!(
            baselines(&inside).len(),
            1,
            "{what}: the area {a:?} spans lines: {inside:?}"
        );
        // From the first glyph of its line to past the last one.
        let first_x = inside.iter().map(|g| g.0).fold(f32::MAX, f32::min);
        let last_x = inside.iter().map(|g| g.0).fold(f32::MIN, f32::max);
        assert!(
            (a.x - first_x).abs() <= 1.0,
            "{what}: {a:?} does not start at its first glyph ({first_x})"
        );
        assert!(
            a.x + a.w > last_x + 1.0,
            "{what}: {a:?} ends before its last glyph ({last_x})"
        );
        // As tall as the line's text, the baseline inside it.
        assert!(
            a.h >= font_pt * 0.9 && a.h <= font_pt * 2.0,
            "{what}: the area {a:?} is not about one {font_pt} pt line tall"
        );
        let baseline = inside[0].1;
        assert!(
            baseline > a.y + 0.1 * a.h && baseline < a.y + 0.5 * a.h,
            "{what}: the baseline {baseline} is not in the lower part of {a:?}"
        );
    }
}

const TWO_LINKS: &str = r##"<!DOCTYPE html><html><head><style>
body { font-family: Helvetica; font-size: 12pt; margin: 0; color: #000000; }
p { margin: 0 0 12pt 0; }
.short { color: #0000ff; }
.wraps { color: #ff0000; }
</style></head><body>
<p>Before <a class="short" href="https://example.com/short">a short link</a> and after it.</p>
<p style="width: 220pt">Some words to fill the line, then <a class="wraps" href="https://example.com/wraps?a=1&amp;b=2">a link whose text is far too long for one line</a> and the rest.</p>
</body></html>"##;

#[test]
fn an_external_link_is_a_uri_link_annotation_over_its_text() {
    let (doc, _) = render(TWO_LINKS, &a4());
    assert_eq!(doc.pages.len(), 1);
    let page = &doc.pages[0];

    let short = areas_of(page, "https://example.com/short");
    assert_eq!(short.len(), 1, "one line, one area: {:?}", links(page));
    assert_areas_cover(&short, &glyphs_in(page, BLUE), 12.0, "short link");

    // Inside the page's content area (20 mm margins on A4).
    let margin = Mm(20.0).into_pt().0;
    let a = short[0];
    assert!(
        a.x >= margin - EPS && a.y + a.h <= Mm(297.0).into_pt().0 - margin + EPS,
        "{a:?}"
    );
    // Not at the start of its line: "Before " comes first.
    assert!(a.x > margin + 20.0, "{a:?}");

    // The href is written as the URI, entities decoded; no border is drawn.
    let annots: Vec<&LinkAnnotation> = page
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::LinkAnnotation { link } => Some(link),
            _ => None,
        })
        .collect();
    assert!(
        annots
            .iter()
            .all(|l| l.border.to_array().get(2) == Some(&0.0)),
        "{annots:?}"
    );
    assert!(annots
        .iter()
        .any(|l| l.actions == Actions::Uri("https://example.com/wraps?a=1&b=2".to_string())));
}

#[test]
fn a_link_that_wraps_has_one_area_per_line() {
    let (doc, _) = render(TWO_LINKS, &a4());
    let page = &doc.pages[0];
    let glyphs = glyphs_in(page, RED);
    let lines = baselines(&glyphs);
    assert!(
        lines.len() >= 2,
        "the link should wrap: baselines {lines:?}"
    );

    let mut areas = areas_of(page, "https://example.com/wraps?a=1&b=2");
    assert_eq!(
        areas.len(),
        lines.len(),
        "one area per line: {areas:?}, lines {lines:?}"
    );
    assert_areas_cover(&areas, &glyphs, 12.0, "wrapping link");

    // Top to bottom, one line apart, and the lines after the first start at the left edge.
    areas.sort_by(|a, b| b.y.partial_cmp(&a.y).unwrap());
    let margin = Mm(20.0).into_pt().0;
    for pair in areas.windows(2) {
        let step = pair[0].y - pair[1].y;
        assert!(
            step > 10.0 && step < 24.0,
            "lines {pair:?} are {step} pt apart"
        );
        assert!(
            (pair[1].x - margin).abs() <= 1.0,
            "a continued line starts at the margin: {pair:?}"
        );
    }
    // The first line starts after "Some words to fill the line, then ".
    assert!(areas[0].x > margin + 50.0, "{:?}", areas[0]);
}

#[test]
fn a_link_cut_by_a_page_break_has_areas_on_both_pages() {
    // Small pages, a spacer that leaves room for two lines on the first page, then a link of
    // many lines in a narrow column.
    let options = GeneratePdfOptions {
        page_width: Some(100.0),
        page_height: Some(80.0),
        margin_top: Some(10.0),
        margin_right: Some(10.0),
        margin_bottom: Some(10.0),
        margin_left: Some(10.0),
        ..Default::default()
    };
    let html = r##"<!DOCTYPE html><html><head><style>
body { font-family: Helvetica; font-size: 10pt; margin: 0; line-height: 14pt; }
.l { color: #ff0000; }
</style></head><body>
<div style="height: 130pt"></div>
<p style="margin: 0; width: 150pt">Go <a class="l" href="https://example.com/long">here and read every one of the many words of this long link that goes on and on over many lines and pages until it ends</a> now.</p>
</body></html>"##;
    let (doc, _) = render(html, &options);
    assert!(
        doc.pages.len() >= 2,
        "the link should reach the second page"
    );

    let page_h = Mm(80.0).into_pt().0;
    let margin = Mm(10.0).into_pt().0;
    let mut pages_with_link = 0;
    for (i, page) in doc.pages.iter().enumerate() {
        let glyphs = glyphs_in(page, RED);
        let areas = areas_of(page, "https://example.com/long");
        if glyphs.is_empty() {
            assert!(
                areas.is_empty(),
                "page {}: areas without the link's text: {areas:?}",
                i + 1
            );
            continue;
        }
        pages_with_link += 1;
        assert_eq!(
            areas.len(),
            baselines(&glyphs).len(),
            "page {}: one area per line",
            i + 1
        );
        assert_areas_cover(&areas, &glyphs, 10.0, &format!("page {}", i + 1));
        for a in &areas {
            assert!(
                a.y >= margin - EPS && a.y + a.h <= page_h - margin + EPS,
                "page {}: {a:?}",
                i + 1
            );
        }
    }
    assert!(
        pages_with_link >= 2,
        "the link's areas should be on two pages"
    );
}

#[test]
fn a_link_to_an_id_jumps_to_the_page_of_that_element() {
    let html = r##"<!DOCTYPE html><html><head><style>
body { font-family: Helvetica; font-size: 12pt; margin: 0; }
h2 { font-size: 16pt; margin: 0 0 6pt 0; }
.toc { color: #008000; }
</style></head><body>
<p>See <a class="toc" href="#part-two">part two</a>, <a href="#nowhere">a missing part</a> and <a href="#top">the top</a>.</p>
<h2 id="part-two" style="break-before: page">Part two</h2>
<p>The second part.</p>
</body></html>"##;
    let options = a4();
    let (doc, warnings) = render(html, &options);
    assert_eq!(doc.pages.len(), 2);

    let first = links(&doc.pages[0]);
    // `#nowhere` has no element: removed, and said so.
    assert_eq!(first.len(), 2, "{first:?}");
    assert!(
        warnings.iter().any(|w| w.msg.contains("#nowhere")),
        "{:?}",
        warnings.iter().map(|w| &w.msg).collect::<Vec<_>>()
    );

    let page_h = Mm(297.0).into_pt().0;
    let content_top = page_h - Mm(20.0).into_pt().0;
    let to_part_two = first
        .iter()
        .find_map(|(area, action)| match action {
            Actions::Goto(Destination::Xyz {
                page, left, top, ..
            }) if *page == 2 => Some((*area, *left, *top)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no jump to page 2 in {first:?}"));
    let (area, left, top) = to_part_two;
    assert_areas_cover(
        &[area],
        &glyphs_in(&doc.pages[0], GREEN),
        12.0,
        "link to #part-two",
    );
    let top = top.expect("a top edge");
    assert!(
        top <= content_top + EPS && top > content_top - 30.0,
        "top of part two: {top}"
    );
    assert!((left.expect("a left edge") - Mm(20.0).into_pt().0).abs() <= 1.0);

    // `#top` with no such element is the top of the first page, as in a browser.
    assert!(first.iter().any(|(_, a)| matches!(
        a,
        Actions::Goto(Destination::Xyz { page: 1, top: Some(t), .. }) if (*t - page_h).abs() < EPS
    )));
}

#[test]
fn the_links_are_written_to_the_pdf() {
    let (doc, _) = render(TWO_LINKS, &a4());
    let bytes = doc.save(&PdfSaveOptions::default(), &mut Vec::new());
    let parsed = lopdf::Document::load_mem(&bytes).expect("the PDF parses");
    let mut uris = Vec::new();
    for (_, page_id) in parsed.get_pages() {
        let page = parsed.get_dictionary(page_id).unwrap();
        let Ok(annots) = page.get(b"Annots") else {
            continue;
        };
        let annots = match annots {
            lopdf::Object::Reference(r) => {
                parsed.get_object(*r).unwrap().as_array().unwrap().clone()
            }
            other => other.as_array().unwrap().clone(),
        };
        for annot in annots {
            let dict = match annot {
                lopdf::Object::Reference(r) => parsed.get_dictionary(r).unwrap().clone(),
                lopdf::Object::Dictionary(d) => d,
                _ => continue,
            };
            assert_eq!(dict.get(b"Subtype").unwrap().as_name().unwrap(), b"Link");
            let action = dict.get(b"A").unwrap();
            let action = match action {
                lopdf::Object::Reference(r) => parsed.get_dictionary(*r).unwrap(),
                lopdf::Object::Dictionary(d) => d,
                _ => panic!("no action dictionary"),
            };
            uris.push(
                String::from_utf8(action.get(b"URI").unwrap().as_str().unwrap().to_vec()).unwrap(),
            );
        }
    }
    uris.sort();
    let wraps = uris
        .iter()
        .filter(|u| u.as_str() == "https://example.com/wraps?a=1&b=2")
        .count();
    assert!(wraps >= 2, "{uris:?}");
    assert_eq!(
        uris.iter()
            .filter(|u| u.as_str() == "https://example.com/short")
            .count(),
        1,
        "{uris:?}"
    );
}

#[test]
fn a_link_that_is_a_block_has_an_area_over_each_line_of_its_text() {
    // The areas come from the text of the page, so a link that is a box of its own is
    // clickable where its text is, one area per line, and a box inside it adds none.
    let html = r##"<!DOCTYPE html><html><head><style>
body { font-family: Helvetica; font-size: 12pt; margin: 0; color: #000000; }
a { color: #ff0000; }
</style></head><body>
<a href="https://example.com/block" style="display: block; width: 120pt; padding: 10pt">a block link whose text takes <span style="display: inline-block">two lines</span></a>
</body></html>"##;
    let (doc, _) = render(html, &a4());
    let page = &doc.pages[0];
    let areas = areas_of(page, "https://example.com/block");
    let glyphs = glyphs_in(page, RED);
    assert_areas_cover(&areas, &glyphs, 12.0, "block link");
    assert_eq!(
        areas.len(),
        baselines(&glyphs).len(),
        "one area per line of the link: {areas:?}"
    );
}
