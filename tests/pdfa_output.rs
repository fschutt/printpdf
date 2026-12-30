//! printpdf writes PDF/A-1b, PDF/A-2b and PDF/X-1a:2001 files that its own preflight accepts.
//!
//! The preflight is the oracle here (see `printpdf::preflight`). It is not a certification, so this
//! file also checks the pieces of the output by hand: the XMP packet, the output intent, the
//! fonts that replace the built-in fonts and the text that `pdftotext` reads back.

use std::collections::BTreeMap;

use lopdf::{Dictionary, Document, Object};
use printpdf::preflight::{Finding, PreflightProfile, Severity};
use printpdf::*;

const FONT: &[u8] = include_bytes!("../examples/assets/fonts/RobotoMedium.ttf");

/// A header-only CMYK ICC profile, as in `tests/output_intent.rs`.
fn header_only_cmyk_profile() -> Vec<u8> {
    let mut icc = vec![0u8; 132];
    icc[0..4].copy_from_slice(&132u32.to_be_bytes()); // size
    icc[8..12].copy_from_slice(&[2, 0x10, 0, 0]); // version 2.1.0
    icc[12..16].copy_from_slice(b"prtr");
    icc[16..20].copy_from_slice(b"CMYK");
    icc[20..24].copy_from_slice(b"Lab ");
    icc[36..40].copy_from_slice(b"acsp");
    icc
}

/// `doc` with the CMYK profile that PDF/X files and CMYK-only PDF/A files need as output intent.
fn with_a_cmyk_profile(mut doc: PdfDocument) -> PdfDocument {
    doc.metadata.info.output_intent = Some(OutputIntent::new(
        IccProfile::new(header_only_cmyk_profile(), IccProfileType::Cmyk),
        "OWN39",
    ));
    doc
}

fn text_at(font: PdfFontHandle, y: f32, text: &str) -> Vec<Op> {
    vec![
        Op::StartTextSection,
        Op::SetTextCursor {
            pos: Point::new(Mm(10.0), Mm(y)),
        },
        Op::SetFont {
            font,
            size: Pt(14.0),
        },
        Op::ShowText {
            items: vec![TextItem::Text(text.to_string())],
        },
        Op::EndTextSection,
    ]
}

/// A 2 x 2 image: DeviceRGB, or DeviceGray when `rgb` is false.
fn image(rgb: bool) -> RawImage {
    if !rgb {
        return RawImage {
            pixels: RawImageData::U8(vec![0, 85, 170, 255]),
            width: 2,
            height: 2,
            data_format: RawImageFormat::R8,
            tag: Vec::new(),
            jpeg: None,
            interpolate: false,
        };
    }
    RawImage {
        pixels: RawImageData::U8(vec![
            255, 0, 0, 0, 255, 0, //
            0, 0, 255, 255, 255, 0,
        ]),
        width: 2,
        height: 2,
        data_format: RawImageFormat::RGB8,
        tag: Vec::new(),
        jpeg: None,
        interpolate: false,
    }
}

fn rect(x: f32, color: Color) -> Vec<Op> {
    vec![
        Op::SetFillColor { col: color },
        Op::DrawRectangle {
            rectangle: Rect {
                mode: Some(PaintMode::Fill),
                ..Rect::from_xywh(Pt(x), Pt(400.0), Pt(100.0), Pt(50.0))
            },
        },
    ]
}

/// Text in a built-in font (replaced by an embedded font, as PDF/A requires) and in an embedded
/// font, a gray rectangle, an image and a link. With `rgb`, the image is RGB and there is also an
/// RGB rectangle; without it no content uses RGB.
fn document(conformance: PdfConformance, rgb: bool) -> PdfDocument {
    let mut doc = PdfDocument::new("PDF/A test");
    doc.metadata.info.conformance = conformance;
    doc.metadata.info.author = "A. Author".to_string();
    doc.metadata.info.creator = "A creator".to_string();
    doc.metadata.info.subject = "A subject".to_string();
    doc.metadata.info.producer = "printpdf tests".to_string();
    doc.metadata.info.keywords = vec!["one".to_string(), "two".to_string()];
    let font = ParsedFont::from_bytes(FONT, 0, &mut Vec::new()).expect("font");
    let id = doc.add_font(&font);
    doc.replace_builtin_font(BuiltinFont::Helvetica, &font);
    let image_id = doc.add_image(&image(rgb));

    let mut ops = Vec::new();
    ops.extend(text_at(
        PdfFontHandle::Builtin(BuiltinFont::Helvetica),
        280.0,
        "Builtin Helvetica text",
    ));
    ops.extend(text_at(
        PdfFontHandle::External(id),
        260.0,
        "Embedded Roboto text",
    ));
    if rgb {
        ops.extend(rect(50.0, Color::Rgb(Rgb::new(0.9, 0.2, 0.1, None))));
    }
    ops.extend(rect(
        200.0,
        Color::Greyscale(Greyscale::new(0.5, None)),
    ));
    ops.push(Op::UseXobject {
        id: image_id,
        transform: XObjectTransform {
            translate_x: Some(Pt(50.0)),
            translate_y: Some(Pt(500.0)),
            dpi: Some(10.0),
            ..Default::default()
        },
    });
    ops.push(Op::LinkAnnotation {
        link: LinkAnnotation::new(
            Rect::from_xywh(Pt(50.0), Pt(300.0), Pt(100.0), Pt(20.0)),
            Actions::uri("https://example.com".to_string()),
            None,
            None,
            None,
        ),
    });
    doc.pages.push(PdfPage::new(Mm(210.0), Mm(297.0), ops));
    with_a_cmyk_profile(doc)
}

fn errors(findings: &[Finding]) -> Vec<(&'static str, &str)> {
    findings
        .iter()
        .filter(|f| f.severity == Severity::Error)
        .map(|f| (f.rule, f.message.as_str()))
        .collect()
}

fn save(doc: &PdfDocument) -> (Vec<u8>, Vec<PdfWarnMsg>) {
    let mut warnings = Vec::new();
    let bytes = doc.save(&PdfSaveOptions::default(), &mut warnings);
    (bytes, warnings)
}

fn load(bytes: &[u8]) -> Document {
    Document::load_mem(bytes).expect("the file loads")
}

fn catalog(doc: &Document) -> Dictionary {
    let root = doc
        .trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .expect("root");
    doc.get_dictionary(root).expect("catalog").clone()
}

fn xmp(doc: &Document) -> String {
    let id = catalog(doc)
        .get(b"Metadata")
        .and_then(Object::as_reference)
        .expect("metadata");
    let stream = doc.get_object(id).and_then(Object::as_stream).expect("stream");
    let bytes = stream.decompressed_content().expect("xmp bytes");
    String::from_utf8(bytes).expect("xmp is UTF-8")
}

fn dictionaries(doc: &Document) -> Vec<&Dictionary> {
    doc.objects
        .values()
        .filter_map(|o| match o {
            Object::Dictionary(d) => Some(d),
            Object::Stream(s) => Some(&s.dict),
            _ => None,
        })
        .collect()
}

fn name_of<'a>(dict: &'a Dictionary, key: &[u8]) -> Option<&'a [u8]> {
    dict.get(key).ok().and_then(|o| o.as_name().ok())
}

/// The font dictionaries with this `/BaseFont` (ignoring a subset prefix).
fn fonts_named<'a>(doc: &'a Document, base: &str) -> Vec<&'a Dictionary> {
    dictionaries(doc)
        .into_iter()
        .filter(|d| name_of(d, b"Type") == Some(b"Font"))
        .filter(|d| {
            name_of(d, b"BaseFont")
                .map(|n| String::from_utf8_lossy(n).ends_with(base))
                .unwrap_or(false)
        })
        .collect()
}

// --- the preflight accepts the files -------------------------------------------------------

#[test]
fn a1b_document_has_no_preflight_errors() {
    let doc = document(PdfConformance::A1B_2005_PDF_1_4, true);
    let report = doc.preflight(PreflightProfile::PdfA1b);
    assert_eq!(errors(&report.findings), Vec::new(), "{:#?}", report.findings);
}

#[test]
fn a2b_document_has_no_preflight_errors() {
    let doc = document(PdfConformance::A2B_2011_PDF_1_7, true);
    let report = doc.preflight(PreflightProfile::PdfA2b);
    assert_eq!(errors(&report.findings), Vec::new(), "{:#?}", report.findings);
}

#[test]
fn x1a_2001_document_has_no_preflight_errors() {
    // No RGB: PDF/X-1a allows only gray, CMYK and spot colours.
    let doc = document(PdfConformance::X1A_2001_PDF_1_3, false);
    let report = doc.preflight(PreflightProfile::PdfX1a_2001);
    assert_eq!(errors(&report.findings), Vec::new(), "{:#?}", report.findings);
}

#[test]
fn x3_2002_document_has_no_preflight_errors_with_a_builtin_font() {
    let doc = document(PdfConformance::X3_2002_PDF_1_3, true);
    let report = doc.preflight(PreflightProfile::PdfX3_2002);
    assert_eq!(errors(&report.findings), Vec::new(), "{:#?}", report.findings);
}

#[test]
fn every_pdfa_variant_passes_the_profile_of_its_part() {
    for (conformance, profile) in [
        (PdfConformance::A1B_2005_PDF_1_4, PreflightProfile::PdfA1b),
        (PdfConformance::A1A_2005_PDF_1_4, PreflightProfile::PdfA1b),
        (PdfConformance::A2_2011_PDF_1_7, PreflightProfile::PdfA2b),
        (PdfConformance::A2A_2011_PDF_1_7, PreflightProfile::PdfA2b),
        (PdfConformance::A2B_2011_PDF_1_7, PreflightProfile::PdfA2b),
        (PdfConformance::A2U_2011_PDF_1_7, PreflightProfile::PdfA2b),
        (PdfConformance::A3_2012_PDF_1_7, PreflightProfile::PdfA2b),
    ] {
        let report = document(conformance.clone(), true).preflight(profile);
        // A-3 names part 3, which the A-2 profile reports as a mismatch of pdfaid:part only.
        let found: Vec<_> = errors(&report.findings)
            .into_iter()
            .filter(|(rule, _)| {
                !(conformance == PdfConformance::A3_2012_PDF_1_7 && *rule == "pdfa-id-mismatch")
            })
            .collect();
        assert_eq!(found, Vec::new(), "{conformance:?}: {:#?}", report.findings);
    }
}

// --- identification, metadata, output intent -----------------------------------------------

#[test]
fn xmp_identifies_the_part_and_level() {
    for (conformance, part, level) in [
        (PdfConformance::A1B_2005_PDF_1_4, "1", "B"),
        (PdfConformance::A2B_2011_PDF_1_7, "2", "B"),
        (PdfConformance::A2_2011_PDF_1_7, "2", "B"),
        (PdfConformance::A3_2012_PDF_1_7, "3", "B"),
    ] {
        let (bytes, _) = save(&document(conformance.clone(), true));
        let text = xmp(&load(&bytes));
        assert!(text.contains("http://www.aiim.org/pdfa/ns/id/"), "{text}");
        assert!(text.contains(&format!("<pdfaid:part>{part}</pdfaid:part>")), "{conformance:?}");
        assert!(
            text.contains(&format!("<pdfaid:conformance>{level}</pdfaid:conformance>")),
            "{conformance:?}"
        );
        assert!(!text.contains("pdfxid") && !text.contains("GTS_PDFXVersion"), "{text}");
    }
}

#[test]
fn the_a_variants_warn_and_claim_level_b() {
    for (conformance, part, word) in [
        (PdfConformance::A1A_2005_PDF_1_4, "1", "level a"),
        (PdfConformance::A2A_2011_PDF_1_7, "2", "level a"),
        (PdfConformance::A2U_2011_PDF_1_7, "2", "level u"),
    ] {
        let (bytes, warnings) = save(&document(conformance.clone(), true));
        assert!(
            warnings
                .iter()
                .any(|w| w.msg.contains(word) && w.msg.contains("claims level b")),
            "{conformance:?}: {warnings:#?}"
        );
        let text = xmp(&load(&bytes));
        assert!(text.contains("<pdfaid:conformance>B</pdfaid:conformance>"), "{text}");
        assert!(text.contains(&format!("<pdfaid:part>{part}</pdfaid:part>")), "{text}");
        assert!(!text.contains("<pdfaid:conformance>A<"), "{text}");
    }
    // The b variants make no such claim, so they do not warn about a level.
    for conformance in [PdfConformance::A1B_2005_PDF_1_4, PdfConformance::A2B_2011_PDF_1_7] {
        let (_, warnings) = save(&document(conformance.clone(), true));
        assert!(
            warnings.iter().all(|w| !w.msg.contains("tagged")),
            "{conformance:?}: {warnings:#?}"
        );
    }
}

#[test]
fn xmp_is_well_formed_with_a_hostile_title() {
    let mut doc = document(PdfConformance::A1B_2005_PDF_1_4, true);
    doc.metadata.info.document_title = "<&\">".to_string();
    doc.metadata.info.author = "A & B <c> \"d\" 'e'".to_string();
    doc.metadata.info.keywords = vec!["a&b".to_string(), "<x>".to_string()];
    doc.metadata.info.subject = "]]><!-- x -->".to_string();
    let (bytes, _) = save(&doc);
    let text = xmp(&load(&bytes));
    // Element text escapes `&`, `<` and `>`; quotes stay as they are.
    assert!(text.contains("&lt;&amp;\"&gt;"), "{text}");
    assert!(text.contains("A &amp; B &lt;c&gt;"), "{text}");
    assert!(!text.contains("<&\">"), "{text}");
    let report = preflight_bytes_a1b(&bytes);
    assert!(
        report.iter().all(|f| f.rule != "xmp-not-well-formed"),
        "{report:#?}"
    );
    assert_eq!(errors(&report), Vec::new(), "{report:#?}");
}

fn preflight_bytes_a1b(bytes: &[u8]) -> Vec<Finding> {
    printpdf::preflight::preflight_bytes(bytes, PreflightProfile::PdfA1b).findings
}

#[test]
fn xmp_repeats_the_values_of_the_info_dictionary() {
    let mut doc = document(PdfConformance::A2B_2011_PDF_1_7, true);
    doc.metadata.info.document_title = "Annual report".to_string();
    let (bytes, _) = save(&doc);
    let loaded = load(&bytes);
    let text = xmp(&loaded);
    assert!(text.contains(">Annual report</rdf:li>"), "{text}");
    assert!(text.contains("<rdf:li>A. Author</rdf:li>"), "{text}");
    assert!(text.contains("<xmp:CreatorTool>A creator</xmp:CreatorTool>"), "{text}");
    assert!(text.contains("<pdf:Producer>printpdf tests</pdf:Producer>"), "{text}");
    assert!(text.contains("<pdf:Keywords>one,two</pdf:Keywords>"), "{text}");
    assert!(text.contains(">A subject</rdf:li>"), "{text}");
    // The dates are ISO 8601, not PDF dates.
    assert!(text.contains("<xmp:CreateDate>1970-01-01T00:00:00+00:00</xmp:CreateDate>"), "{text}");
    assert!(!text.contains("D:1970"), "{text}");

    let info_id = loaded
        .trailer
        .get(b"Info")
        .and_then(Object::as_reference)
        .expect("info");
    let info = loaded.get_dictionary(info_id).expect("info dictionary");
    assert!(info.get(b"Title").is_ok() && info.get(b"Author").is_ok());
    assert!(
        info.get(b"GTS_PDFXVersion").is_err(),
        "a PDF/A file has no /GTS_PDFXVersion"
    );
}

#[test]
fn the_output_intent_of_pdfa_is_srgb() {
    for conformance in [PdfConformance::A1B_2005_PDF_1_4, PdfConformance::A2B_2011_PDF_1_7] {
        let (bytes, warnings) = save(&document(conformance.clone(), true));
        let loaded = load(&bytes);
        let cat = catalog(&loaded);
        let intents = cat.get(b"OutputIntents").and_then(Object::as_array).expect("intents");
        assert_eq!(intents.len(), 1);
        let intent = intents[0].as_dict().expect("intent");
        assert_eq!(name_of(intent, b"S"), Some(&b"GTS_PDFA1"[..]));
        assert!(intent.get(b"OutputConditionIdentifier").is_ok());
        assert!(intent.get(b"Info").is_ok());
        let profile = intent
            .get(b"DestOutputProfile")
            .and_then(Object::as_reference)
            .expect("profile");
        let stream = loaded.get_object(profile).and_then(Object::as_stream).expect("stream");
        assert_eq!(stream.dict.get(b"N").and_then(Object::as_i64).ok(), Some(3));
        let data = stream.decompressed_content().expect("profile bytes");
        assert_eq!(data.get(36..40), Some(&b"acsp"[..]));
        assert_eq!(data.get(16..20), Some(&b"RGB "[..]));
        assert!(
            warnings.iter().all(|w| !w.msg.contains("DeviceCMYK")),
            "{warnings:#?}"
        );
    }
}

#[test]
fn a_cmyk_only_pdfa_document_gets_the_cmyk_profile() {
    let mut doc = document(PdfConformance::A1B_2005_PDF_1_4, false);
    if let Some(page) = doc.pages.first_mut() {
        page.ops.extend(rect(
            300.0,
            Color::Cmyk(Cmyk::new(0.1, 0.2, 0.3, 0.4, None)),
        ));
    }
    let report = doc.preflight(PreflightProfile::PdfA1b);
    assert_eq!(errors(&report.findings), Vec::new(), "{:#?}", report.findings);

    let (bytes, _) = save(&doc);
    let loaded = load(&bytes);
    let cat = catalog(&loaded);
    let intent = cat
        .get(b"OutputIntents")
        .and_then(Object::as_array)
        .expect("intents")[0]
        .as_dict()
        .expect("intent")
        .clone();
    assert_eq!(name_of(&intent, b"S"), Some(&b"GTS_PDFA1"[..]));
    let profile = intent
        .get(b"DestOutputProfile")
        .and_then(Object::as_reference)
        .expect("profile");
    let stream = loaded.get_object(profile).and_then(Object::as_stream).expect("stream");
    assert_eq!(stream.dict.get(b"N").and_then(Object::as_i64).ok(), Some(4));
}

#[test]
fn rgb_and_cmyk_together_in_pdfa_warn() {
    let mut doc = document(PdfConformance::A2B_2011_PDF_1_7, true);
    if let Some(page) = doc.pages.first_mut() {
        page.ops.extend(rect(
            300.0,
            Color::Cmyk(Cmyk::new(0.1, 0.2, 0.3, 0.4, None)),
        ));
    }
    let (_, warnings) = save(&doc);
    assert!(
        warnings.iter().any(|w| w.msg.contains("DeviceCMYK")),
        "{warnings:#?}"
    );
}

#[test]
fn x1a_2001_writes_an_output_intent_and_warns_about_rgb() {
    let (bytes, warnings) = save(&document(PdfConformance::X1A_2001_PDF_1_3, false));
    let loaded = load(&bytes);
    let cat = catalog(&loaded);
    let intent = cat
        .get(b"OutputIntents")
        .and_then(Object::as_array)
        .expect("X-1a:2001 has an output intent")[0]
        .as_dict()
        .expect("intent")
        .clone();
    assert_eq!(name_of(&intent, b"S"), Some(&b"GTS_PDFX"[..]));
    assert!(intent.get(b"DestOutputProfile").is_ok());
    assert!(warnings.iter().all(|w| !w.msg.contains("DeviceRGB")), "{warnings:#?}");

    let (_, warnings) = save(&document(PdfConformance::X1A_2001_PDF_1_3, true));
    assert!(warnings.iter().any(|w| w.msg.contains("DeviceRGB")), "{warnings:#?}");
}

#[test]
fn header_version_trailer_id_and_binary_comment() {
    for (conformance, version) in [
        (PdfConformance::A1B_2005_PDF_1_4, "1.4"),
        (PdfConformance::A2B_2011_PDF_1_7, "1.7"),
        (PdfConformance::A3_2012_PDF_1_7, "1.7"),
        (PdfConformance::X1A_2001_PDF_1_3, "1.3"),
    ] {
        let (bytes, _) = save(&document(conformance.clone(), false));
        assert!(
            bytes.starts_with(format!("%PDF-{version}\n").as_bytes()),
            "{conformance:?}"
        );
        // The binary comment: a line of four bytes above 127 after the header.
        let second_line = bytes
            .split(|b| *b == b'\n')
            .nth(1)
            .expect("second line");
        assert!(
            second_line.starts_with(b"%") && second_line.iter().skip(1).filter(|b| **b > 127).count() >= 4,
            "{conformance:?}"
        );
        let loaded = load(&bytes);
        let id = loaded.trailer.get(b"ID").and_then(Object::as_array).expect("ID");
        assert_eq!(id.len(), 2);
    }
}

#[test]
fn a_saved_pdfa_file_reads_back_as_pdfa() {
    for conformance in [
        PdfConformance::A1B_2005_PDF_1_4,
        PdfConformance::A2B_2011_PDF_1_7,
        PdfConformance::A3_2012_PDF_1_7,
    ] {
        let (bytes, _) = save(&document(conformance.clone(), true));
        let parsed = PdfDocument::parse(&bytes, &PdfParseOptions::default(), &mut Vec::new())
            .expect("parse");
        assert_eq!(parsed.metadata.info.conformance, conformance);
        // The font that replaces the built-in font reads back with the same text.
        let text = parsed.extract_text().concat().concat();
        assert!(text.contains("Builtin Helvetica text"), "{text:?}");
    }
}

// --- built-in fonts --------------------------------------------------------------------------

fn builtin_document(conformance: PdfConformance, font: BuiltinFont, text: &str) -> PdfDocument {
    let mut doc = PdfDocument::new("Built-in fonts");
    doc.metadata.info.conformance = conformance;
    doc.pages.push(PdfPage::new(
        Mm(210.0),
        Mm(297.0),
        text_at(PdfFontHandle::Builtin(font), 280.0, text),
    ));
    doc
}

/// [`builtin_document`] with the built-in font replaced by Roboto.
fn replaced_document(conformance: PdfConformance, font: BuiltinFont, text: &str) -> PdfDocument {
    let mut doc = builtin_document(conformance, font, text);
    let roboto = ParsedFont::from_bytes(FONT, 0, &mut Vec::new()).expect("font");
    doc.replace_builtin_font(font, &roboto);
    doc
}

// With the feature `include_base_fonts` the bundled fonts are embedded instead.
#[cfg(not(feature = "include_base_fonts"))]
#[test]
fn a_builtin_font_is_named_and_the_standards_that_need_embedding_warn() {
    for (conformance, must_embed) in [
        (PdfConformance::A1B_2005_PDF_1_4, true),
        (PdfConformance::A2B_2011_PDF_1_7, true),
        (PdfConformance::X1A_2001_PDF_1_3, true),
        (PdfConformance::X3_2002_PDF_1_3, true),
        (PdfConformance::default(), false),
    ] {
        let (bytes, warnings) = save(&builtin_document(
            conformance.clone(),
            BuiltinFont::TimesRoman,
            "Hello W\u{F6}rld",
        ));
        let loaded = load(&bytes);
        let fonts = fonts_named(&loaded, "Times-Roman");
        assert_eq!(fonts.len(), 1, "{conformance:?}");
        let font = fonts[0];
        assert_eq!(name_of(font, b"Subtype"), Some(&b"Type1"[..]), "{conformance:?}");
        assert_eq!(name_of(font, b"Encoding"), Some(&b"WinAnsiEncoding"[..]));
        assert!(font.get(b"FontDescriptor").is_err(), "{conformance:?}");
        let warned = warnings
            .iter()
            .any(|w| w.msg.contains("Times-Roman") && w.msg.contains("is not embedded"));
        assert_eq!(warned, must_embed, "{conformance:?}: {warnings:#?}");
    }
}

// With the feature `include_base_fonts` the bundled fonts are embedded instead.
#[cfg(not(feature = "include_base_fonts"))]
#[test]
fn a_builtin_font_without_a_replacement_fails_the_preflight() {
    for font in [BuiltinFont::Helvetica, BuiltinFont::Symbol, BuiltinFont::ZapfDingbats] {
        let doc = builtin_document(PdfConformance::A1B_2005_PDF_1_4, font, "abc");
        let report = doc.preflight(PreflightProfile::PdfA1b);
        assert!(
            errors(&report.findings).iter().any(|(rule, _)| *rule == "font-not-embedded"),
            "{font:?}"
        );
    }
}

#[test]
fn a_replaced_builtin_font_is_embedded() {
    let text = "Hello W\u{F6}rld";
    let (bytes, warnings) =
        save(&replaced_document(PdfConformance::A2B_2011_PDF_1_7, BuiltinFont::TimesRoman, text));
    assert!(warnings.is_empty(), "{warnings:#?}");
    let loaded = load(&bytes);
    assert!(fonts_named(&loaded, "Times-Roman").is_empty(), "the standard font is not named");
    let programs = dictionaries(&loaded)
        .into_iter()
        .filter(|d| d.has(b"FontFile2"))
        .count();
    assert_eq!(programs, 1, "the replacement is embedded");

    let parsed = PdfDocument::parse(&bytes, &PdfParseOptions::default(), &mut Vec::new())
        .expect("parse");
    assert_eq!(parsed.extract_text().concat().concat(), text);
}

#[test]
fn every_replaced_builtin_font_passes_the_preflight() {
    for font in BuiltinFont::all_ids() {
        let doc =
            replaced_document(PdfConformance::A2B_2011_PDF_1_7, font, "Quick brown fox 0123");
        let (_, warnings) = save(&doc);
        assert!(warnings.is_empty(), "{font:?}: {warnings:#?}");
        let report = doc.preflight(PreflightProfile::PdfA2b);
        assert_eq!(errors(&report.findings), Vec::new(), "{font:?}: {:#?}", report.findings);
    }
}

#[test]
fn a_replaced_font_used_in_a_form_is_embedded() {
    let roboto = ParsedFont::from_bytes(FONT, 0, &mut Vec::new()).expect("font");
    let ops = text_at(PdfFontHandle::Builtin(BuiltinFont::Courier), 10.0, "in a form");
    let bbox = Rect::from_xywh(Pt(0.0), Pt(0.0), Pt(200.0), Pt(50.0));

    // A form without resources of its own uses the replacement of the document, and a form with
    // resources the replacement in them.
    let mut own = PdfResources::default();
    own.fonts.map.insert(
        FontId(BuiltinFont::Courier.get_pdf_id().to_string()),
        PdfFont::new(roboto.clone()),
    );
    for form in [
        FormXObject::new(bbox.clone(), ops.clone()),
        FormXObject::new(bbox, ops).with_resources(own),
    ] {
        let mut doc = PdfDocument::new("Form");
        doc.metadata.info.conformance = PdfConformance::A2B_2011_PDF_1_7;
        if form.resources.is_none() {
            doc.replace_builtin_font(BuiltinFont::Courier, &roboto);
        }
        let id = doc.add_form(&form);
        doc.pages.push(PdfPage::new(
            Mm(210.0),
            Mm(297.0),
            vec![Op::UseXobject {
                id,
                transform: XObjectTransform::default(),
            }],
        ));
        let (_, warnings) = save(&doc);
        assert!(warnings.is_empty(), "{warnings:#?}");
        let report = doc.preflight(PreflightProfile::PdfA2b);
        assert_eq!(errors(&report.findings), Vec::new(), "{:#?}", report.findings);
    }
}

/// HTML set in a built-in font and saved as PDF/A with a replacement: the glyph ids of the layout
/// (the one-byte codes of the metrics face) are written as the glyphs of the replacement.
#[cfg(feature = "html")]
#[test]
fn html_in_a_replaced_builtin_font_is_embedded() {
    let html = r#"<html><body><p style="font-family: Helvetica; font-size: 12pt">Grüße, world</p></body></html>"#;
    let mut doc = PdfDocument::from_html(
        html,
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &mut Vec::new(),
    )
    .expect("HTML renders");
    doc.metadata.info.conformance = PdfConformance::A2B_2011_PDF_1_7;
    let roboto = ParsedFont::from_bytes(FONT, 0, &mut Vec::new()).expect("font");
    doc.replace_builtin_font(BuiltinFont::Helvetica, &roboto);

    let (bytes, warnings) = save(&doc);
    assert!(!warnings.iter().any(|w| w.msg.contains("is not embedded")), "{warnings:#?}");
    let loaded = load(&bytes);
    assert!(fonts_named(&loaded, "Helvetica").is_empty(), "the standard font is not named");
    let parsed = PdfDocument::parse(&bytes, &PdfParseOptions::default(), &mut Vec::new())
        .expect("parse");
    let text = parsed.extract_text().concat().concat();
    assert!(text.contains("Gr\u{FC}\u{DF}e") && text.contains("world"), "{text:?}");
    let report = doc.preflight(PreflightProfile::PdfA2b);
    assert_eq!(errors(&report.findings), Vec::new(), "{:#?}", report.findings);
}

/// `pdftotext` output of `bytes`, or `None` when the tool is not installed.
fn pdftotext(bytes: &[u8], name: &str) -> Option<String> {
    let path = std::env::temp_dir().join(format!("printpdf-pdfa-output-{}-{name}.pdf", std::process::id()));
    std::fs::write(&path, bytes).ok()?;
    // `-enc UTF-8`: on Windows pdftotext writes the console code page by default.
    let output = std::process::Command::new("pdftotext")
        .arg("-enc")
        .arg("UTF-8")
        .arg(&path)
        .arg("-")
        .output()
        .ok();
    let _ = std::fs::remove_file(&path);
    let output = output?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).to_string())
}

#[test]
fn pdftotext_reads_the_same_text_with_a_replacement() {
    let text = "Gr\u{FC}\u{DF}e \u{2013} \u{201C}quoted\u{201D} caf\u{E9} \u{20AC}5 and \u{2026}";
    for font in [BuiltinFont::Helvetica, BuiltinFont::TimesItalic, BuiltinFont::Courier] {
        let plain = save(&builtin_document(PdfConformance::default(), font, text)).0;
        let embedded = save(&replaced_document(PdfConformance::A2B_2011_PDF_1_7, font, text)).0;
        let (Some(a), Some(b)) = (pdftotext(&plain, "plain"), pdftotext(&embedded, "embedded")) else {
            eprintln!("pdftotext is not installed or failed; skipping the text comparison");
            return;
        };
        assert!(a.contains("quoted"), "{font:?}: {a:?}");
        assert_eq!(a, b, "{font:?}");
        assert!(b.contains("caf\u{E9}") && b.contains("\u{20AC}5"), "{font:?}: {b:?}");
    }
}

// --- the fonts of the feature `include_base_fonts` ---------------------------------------------

/// The `/BaseFont` of every font dictionary of `doc`.
#[cfg(feature = "include_base_fonts")]
fn base_fonts(doc: &Document) -> Vec<String> {
    dictionaries(doc)
        .into_iter()
        .filter(|d| name_of(d, b"Type") == Some(&b"Font"[..]))
        .filter_map(|d| name_of(d, b"BaseFont"))
        .map(|name| String::from_utf8_lossy(name).to_string())
        .collect()
}

#[cfg(feature = "include_base_fonts")]
#[test]
fn the_bundled_fonts_replace_the_builtin_ones_where_fonts_must_be_embedded() {
    for (conformance, profile) in [
        (PdfConformance::A1B_2005_PDF_1_4, PreflightProfile::PdfA1b),
        (PdfConformance::A2B_2011_PDF_1_7, PreflightProfile::PdfA2b),
        (PdfConformance::X1A_2001_PDF_1_3, PreflightProfile::PdfX1a_2001),
        (PdfConformance::X3_2002_PDF_1_3, PreflightProfile::PdfX3_2002),
    ] {
        for font in BuiltinFont::all_ids() {
            let doc = with_a_cmyk_profile(builtin_document(
                conformance.clone(),
                font,
                "Quick brown fox 0123",
            ));
            let (bytes, warnings) = save(&doc);
            assert!(warnings.is_empty(), "{conformance:?} {font:?}: {warnings:#?}");
            let loaded = load(&bytes);
            // The standard font is not named (`fonts_named` would match `FoxitSymbol` too).
            assert!(
                !base_fonts(&loaded).iter().any(|name| name == font.get_id()),
                "{conformance:?} {font:?}"
            );
            assert!(
                base_fonts(&loaded).iter().any(|name| name.contains("Foxit")),
                "{conformance:?} {font:?}: {:?}",
                base_fonts(&loaded)
            );
            let programs = dictionaries(&loaded)
                .into_iter()
                .filter(|d| d.has(b"FontFile2"))
                .count();
            assert_eq!(programs, 1, "{conformance:?} {font:?}");
            let report = doc.preflight(profile);
            assert_eq!(
                errors(&report.findings),
                Vec::new(),
                "{conformance:?} {font:?}: {:#?}",
                report.findings
            );
        }
    }
    // With a conformance that does not require embedded fonts, the standard font is named as
    // without the feature.
    let (bytes, warnings) = save(&builtin_document(
        PdfConformance::default(),
        BuiltinFont::TimesRoman,
        "Hello",
    ));
    assert!(warnings.is_empty(), "{warnings:#?}");
    let loaded = load(&bytes);
    assert_eq!(fonts_named(&loaded, "Times-Roman").len(), 1);
    assert!(!base_fonts(&loaded).iter().any(|name| name.contains("Foxit")));
}

#[cfg(feature = "include_base_fonts")]
#[test]
fn a_replacement_of_the_document_wins_over_the_bundled_font() {
    let (bytes, warnings) = save(&replaced_document(
        PdfConformance::A2B_2011_PDF_1_7,
        BuiltinFont::Helvetica,
        "Hello",
    ));
    assert!(warnings.is_empty(), "{warnings:#?}");
    let names = base_fonts(&load(&bytes));
    assert!(names.iter().any(|name| name.contains("Roboto")), "{names:?}");
    assert!(!names.iter().any(|name| name.contains("Foxit")), "{names:?}");
}

#[cfg(feature = "include_base_fonts")]
#[test]
fn a_bundled_font_used_in_a_form_is_embedded() {
    let ops = text_at(PdfFontHandle::Builtin(BuiltinFont::Courier), 10.0, "in a form");
    let bbox = Rect::from_xywh(Pt(0.0), Pt(0.0), Pt(200.0), Pt(50.0));
    for form in [
        FormXObject::new(bbox.clone(), ops.clone()),
        FormXObject::new(bbox.clone(), ops.clone()).with_resources(PdfResources::default()),
    ] {
        let mut doc = PdfDocument::new("Form");
        doc.metadata.info.conformance = PdfConformance::A2B_2011_PDF_1_7;
        let id = doc.add_form(&form);
        doc.pages.push(PdfPage::new(
            Mm(210.0),
            Mm(297.0),
            vec![Op::UseXobject {
                id,
                transform: XObjectTransform::default(),
            }],
        ));
        let (bytes, warnings) = save(&doc);
        assert!(warnings.is_empty(), "{warnings:#?}");
        assert!(base_fonts(&load(&bytes)).iter().any(|name| name.contains("FoxitFixed")));
        let report = doc.preflight(PreflightProfile::PdfA2b);
        assert_eq!(errors(&report.findings), Vec::new(), "{:#?}", report.findings);
    }
}

/// HTML set in the standard fonts and saved as PDF/A: the glyph ids of the layout (the one-byte
/// codes of the metrics faces) are written as the glyphs of the bundled fonts.
#[cfg(all(feature = "html", feature = "include_base_fonts"))]
#[test]
fn html_in_a_builtin_font_embeds_the_bundled_font() {
    let html = r#"<html><body>
        <p style="font-family: Helvetica; font-size: 12pt">Grüße, world</p>
        <p style="font-family: Times; font-size: 12pt; font-style: italic">café 5€</p>
        <p style="font-family: Courier; font-size: 12pt; font-weight: bold">mono</p>
    </body></html>"#;
    let mut doc = PdfDocument::from_html(
        html,
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &mut Vec::new(),
    )
    .expect("HTML renders");
    doc.metadata.info.conformance = PdfConformance::A2B_2011_PDF_1_7;

    let (bytes, warnings) = save(&doc);
    assert!(!warnings.iter().any(|w| w.msg.contains("is not embedded")), "{warnings:#?}");
    let loaded = load(&bytes);
    let names = base_fonts(&loaded);
    for family in ["FoxitSans", "FoxitSerif-Italic", "FoxitFixed-Bold"] {
        assert!(names.iter().any(|name| name.ends_with(family)), "{family}: {names:?}");
    }
    let parsed = PdfDocument::parse(&bytes, &PdfParseOptions::default(), &mut Vec::new())
        .expect("parse");
    let text = parsed.extract_text().concat().concat();
    for word in ["Gr\u{FC}\u{DF}e", "world", "caf\u{E9}", "5\u{20AC}", "mono"] {
        assert!(text.contains(word), "{word}: {text:?}");
    }
    let report = doc.preflight(PreflightProfile::PdfA2b);
    assert_eq!(errors(&report.findings), Vec::new(), "{:#?}", report.findings);
}

#[cfg(feature = "include_base_fonts")]
#[test]
fn pdftotext_reads_the_same_text_with_a_bundled_font() {
    let text = "Gr\u{FC}\u{DF}e \u{2013} \u{201C}quoted\u{201D} caf\u{E9} \u{20AC}5 and \u{2026}";
    for font in [BuiltinFont::Helvetica, BuiltinFont::TimesItalic, BuiltinFont::CourierBold] {
        let plain = save(&builtin_document(PdfConformance::default(), font, text)).0;
        let embedded = save(&builtin_document(PdfConformance::A2B_2011_PDF_1_7, font, text)).0;
        let (Some(a), Some(b)) = (pdftotext(&plain, "plain"), pdftotext(&embedded, "bundled")) else {
            eprintln!("pdftotext is not installed or failed; skipping the text comparison");
            return;
        };
        assert!(a.contains("quoted"), "{font:?}: {a:?}");
        assert_eq!(a, b, "{font:?}");
    }
}

// --- warnings about content that a standard does not allow -------------------------------------

#[test]
fn transparency_warns_in_pdfa1_and_not_in_pdfa2() {
    let build = |conformance: PdfConformance| {
        let mut doc = document(conformance, true);
        let gs = doc.add_graphics_state(ExtendedGraphicsState::default().with_current_fill_alpha(0.5));
        if let Some(page) = doc.pages.first_mut() {
            page.ops.insert(0, Op::LoadGraphicsState { gs });
        }
        doc
    };
    let (_, warnings) = save(&build(PdfConformance::A1B_2005_PDF_1_4));
    assert!(
        warnings.iter().any(|w| w.msg.contains("transparency")),
        "{warnings:#?}"
    );
    let report = build(PdfConformance::A1B_2005_PDF_1_4).preflight(PreflightProfile::PdfA1b);
    assert!(report.findings.iter().any(|f| f.rule == "transparency-alpha"));

    let (_, warnings) = save(&build(PdfConformance::A2B_2011_PDF_1_7));
    assert!(
        warnings.iter().all(|w| !w.msg.contains("transparency")),
        "{warnings:#?}"
    );
    let report = build(PdfConformance::A2B_2011_PDF_1_7).preflight(PreflightProfile::PdfA2b);
    assert_eq!(errors(&report.findings), Vec::new(), "{:#?}", report.findings);
}

#[test]
fn an_rgba_image_is_transparency_in_pdfa1() {
    let mut doc = document(PdfConformance::A1B_2005_PDF_1_4, true);
    let rgba = RawImage {
        pixels: RawImageData::U8(vec![255, 0, 0, 128, 0, 255, 0, 255, 0, 0, 255, 255, 9, 9, 9, 0]),
        width: 2,
        height: 2,
        data_format: RawImageFormat::RGBA8,
        tag: Vec::new(),
        jpeg: None,
        interpolate: false,
    };
    let id = doc.add_image(&rgba);
    if let Some(page) = doc.pages.first_mut() {
        page.ops.push(Op::UseXobject {
            id,
            transform: XObjectTransform::default(),
        });
    }
    let (_, warnings) = save(&doc);
    assert!(
        warnings.iter().any(|w| w.msg.contains("soft mask")),
        "{warnings:#?}"
    );
}

#[test]
fn image_interpolation_is_turned_off_in_pdfa() {
    // An image of the model, and one that is written as it is.
    let stream = ExternalStream {
        dict: BTreeMap::from([
            ("Type".to_string(), DictItem::Name(b"XObject".to_vec())),
            ("Subtype".to_string(), DictItem::Name(b"Image".to_vec())),
            ("Width".to_string(), DictItem::Int(1)),
            ("Height".to_string(), DictItem::Int(1)),
            ("BitsPerComponent".to_string(), DictItem::Int(8)),
            ("ColorSpace".to_string(), DictItem::Name(b"DeviceGray".to_vec())),
            ("Interpolate".to_string(), DictItem::Bool(true)),
        ]),
        content: vec![128],
        compress: false,
    };
    for (conformance, allowed) in [
        (PdfConformance::A1B_2005_PDF_1_4, false),
        (PdfConformance::A2B_2011_PDF_1_7, false),
        (PdfConformance::A3_2012_PDF_1_7, false),
        (PdfConformance::default(), true),
    ] {
        let mut doc = document(conformance, true);
        for xobject in doc.resources.xobjects.map.values_mut() {
            if let XObject::Image(image) = xobject {
                // With an alpha channel there is also a soft mask.
                image.pixels = RawImageData::U8(vec![99; 2 * 2 * 4]);
                image.data_format = RawImageFormat::RGBA8;
                image.interpolate = true;
            }
        }
        doc.resources.xobjects.map.insert(
            XObjectId::new(),
            XObject::External(ExternalXObject {
                stream: stream.clone(),
                width: Some(Px(1)),
                height: Some(Px(1)),
                dpi: None,
            }),
        );
        let (bytes, warnings) = save(&doc);
        let written: Vec<bool> = load(&bytes)
            .objects
            .values()
            .filter_map(|o| o.as_stream().ok()?.dict.get(b"Interpolate").ok()?.as_bool().ok())
            .collect();
        assert_eq!(written, [allowed; 3]);
        let warned = warnings.iter().any(|w| w.msg.contains("/Interpolate"));
        assert_eq!(warned, !allowed, "{warnings:#?}");
    }
}

#[test]
fn layers_warn_in_pdfa1() {
    let mut doc = document(PdfConformance::A1B_2005_PDF_1_4, true);
    let layer = doc.add_layer(&Layer {
        name: "Notes".to_string(),
        creator: "tests".to_string(),
        intent: LayerIntent::View,
        usage: LayerSubtype::Artwork,
    });
    if let Some(page) = doc.pages.first_mut() {
        page.ops.insert(0, Op::BeginLayer { layer_id: layer });
        page.ops.push(Op::EndLayer);
    }
    let (_, warnings) = save(&doc);
    assert!(
        warnings.iter().any(|w| w.msg.contains("layers")),
        "{warnings:#?}"
    );
    let report = doc.preflight(PreflightProfile::PdfA1b);
    assert!(report.findings.iter().any(|f| f.rule == "optional-content"));
}

#[test]
fn the_default_conformance_is_unchanged() {
    // No XMP, no output intent, Type1 fonts, version 1.3, and no warning from the standards.
    let (bytes, warnings) = save(&document(PdfConformance::default(), true));
    assert!(bytes.starts_with(b"%PDF-1.3\n"));
    let loaded = load(&bytes);
    let cat = catalog(&loaded);
    assert!(cat.get(b"Metadata").is_err());
    assert!(cat.get(b"OutputIntents").is_err());
    assert!(warnings.is_empty(), "{warnings:#?}");
}

fn with_tdm_rep(mut doc: PdfDocument) -> PdfDocument {
    doc.metadata.xmp.get_or_insert_with(Default::default).extensions.push(XmpExtension::tdm_rep(
        true,
        Some("https://example.com/tdm/policy.json"),
    ));
    doc
}

#[test]
fn xmp_extensions_get_an_xmp_packet_without_a_standard() {
    let (bytes, warnings) = save(&with_tdm_rep(document(PdfConformance::default(), true)));
    assert!(warnings.is_empty(), "{warnings:#?}");
    assert!(bytes.starts_with(b"%PDF-1.4\n"), "metadata streams are PDF 1.4");
    let xmp = xmp(&load(&bytes));
    assert!(xmp.contains("<tdm:reservation>1</tdm:reservation>"), "{xmp}");
    assert!(xmp.contains("<tdm:policy>https://example.com/tdm/policy.json</tdm:policy>"));
    assert!(xmp.contains("<rdf:li xml:lang=\"x-default\">PDF/A test</rdf:li>"), "the title");
    assert!(!xmp.contains("pdfaid:") && !xmp.contains("GTS_PDFX"), "no claim of a standard");
}

#[test]
fn verapdf_accepts_tdm_rep_in_a2b() {
    let doc = with_tdm_rep(document(PdfConformance::A2B_2011_PDF_1_7, true));
    assert_verapdf("2b", &doc, &PdfSaveOptions::default(), "a2b-tdmrep");
}

// --- other tools -------------------------------------------------------------------------------

#[test]
fn qpdf_accepts_the_files() {
    let Ok(version) = std::process::Command::new("qpdf").arg("--version").output() else {
        eprintln!("qpdf is not installed; skipping");
        return;
    };
    assert!(version.status.success());
    for (name, doc) in [
        ("a1b", document(PdfConformance::A1B_2005_PDF_1_4, true)),
        ("a2b", document(PdfConformance::A2B_2011_PDF_1_7, true)),
        ("x1a", document(PdfConformance::X1A_2001_PDF_1_3, false)),
    ] {
        let (bytes, _) = save(&doc);
        let path = std::env::temp_dir().join(format!("printpdf-pdfa-qpdf-{}-{name}.pdf", std::process::id()));
        std::fs::write(&path, &bytes).expect("write");
        let output = std::process::Command::new("qpdf")
            .arg("--check")
            .arg(&path)
            .output()
            .expect("run qpdf");
        let _ = std::fs::remove_file(&path);
        assert!(
            output.status.success(),
            "{name}: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

/// veraPDF is the reference validator for PDF/A. The test runs it when `verapdf` is on the PATH
/// (`brew install verapdf`) and skips otherwise. The set `PRINTPDF_VERAPDF=1` makes a missing
/// validator a failure, for CI jobs that install it.
fn verapdf_report(flavour: &str, bytes: &[u8], name: &str) -> Option<(bool, String)> {
    let path = std::env::temp_dir().join(format!("printpdf-verapdf-{}-{name}.pdf", std::process::id()));
    std::fs::write(&path, bytes).expect("write the temporary PDF");
    let output = std::process::Command::new("verapdf")
        .args(["--flavour", flavour, "--format", "text"])
        .arg(&path)
        .output();
    // PRINTPDF_VERAPDF_KEEP=<dir> keeps a copy of each file, to run veraPDF by hand.
    if let Some(dir) = std::env::var_os("PRINTPDF_VERAPDF_KEEP") {
        let _ = std::fs::copy(&path, std::path::Path::new(&dir).join(format!("{name}.pdf")));
    }
    let _ = std::fs::remove_file(&path);
    match output {
        Ok(o) => Some((
            o.status.success(),
            format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
        )),
        Err(_) => {
            assert!(
                std::env::var_os("PRINTPDF_VERAPDF").is_none(),
                "PRINTPDF_VERAPDF is set but verapdf cannot be run"
            );
            eprintln!("verapdf is not installed; skipping");
            None
        }
    }
}

#[test]
fn verapdf_accepts_a2b() {
    let (bytes, _) = save(&document(PdfConformance::A2B_2011_PDF_1_7, true));
    if let Some((ok, text)) = verapdf_report("2b", &bytes, "a2b") {
        assert!(ok, "veraPDF rejects the PDF/A-2b file:\n{text}");
    }
}

#[test]
fn verapdf_accepts_a1b() {
    let (bytes, _) = save(&document(PdfConformance::A1B_2005_PDF_1_4, true));
    if let Some((ok, text)) = verapdf_report("1b", &bytes, "a1b") {
        assert!(ok, "veraPDF rejects the PDF/A-1b file:\n{text}");
    }
}

fn assert_verapdf(flavour: &str, doc: &PdfDocument, opts: &PdfSaveOptions, name: &str) {
    let mut warnings = Vec::new();
    let bytes = doc.save(opts, &mut warnings);
    if let Some((ok, text)) = verapdf_report(flavour, &bytes, name) {
        assert!(ok, "veraPDF rejects {name} ({flavour}):\n{text}");
    }
}

/// Only built-in fonts, which a TrueType font replaces.
fn builtin_only(conformance: PdfConformance) -> PdfDocument {
    let mut doc = PdfDocument::new("Built-in only");
    doc.metadata.info.conformance = conformance;
    let roboto = ParsedFont::from_bytes(FONT, 0, &mut Vec::new()).expect("font");
    doc.replace_builtin_font(BuiltinFont::Helvetica, &roboto);
    doc.replace_builtin_font(BuiltinFont::TimesBoldItalic, &roboto);
    let mut ops = text_at(PdfFontHandle::Builtin(BuiltinFont::Helvetica), 280.0, "Plain Helvetica");
    ops.extend(text_at(PdfFontHandle::Builtin(BuiltinFont::TimesBoldItalic), 260.0, "Times caf\u{E9}"));
    ops.extend(rect(50.0, Color::Greyscale(Greyscale::new(0.3, None))));
    doc.pages.push(PdfPage::new(Mm(210.0), Mm(297.0), ops));
    doc
}

#[test]
fn verapdf_accepts_builtin_fonts_only() {
    for (flavour, c) in [("1b", PdfConformance::A1B_2005_PDF_1_4), ("2b", PdfConformance::A2B_2011_PDF_1_7)] {
        assert_verapdf(flavour, &builtin_only(c), &PdfSaveOptions::default(), &format!("builtin-{flavour}"));
    }
}

/// All 14 built-in fonts without a replacement, which the feature `include_base_fonts` embeds.
#[cfg(feature = "include_base_fonts")]
#[test]
fn verapdf_accepts_the_bundled_fonts() {
    for (flavour, c) in [("1b", PdfConformance::A1B_2005_PDF_1_4), ("2b", PdfConformance::A2B_2011_PDF_1_7)] {
        let mut doc = PdfDocument::new("Bundled fonts");
        doc.metadata.info.conformance = c;
        let mut ops = Vec::new();
        for (i, font) in BuiltinFont::all_ids().into_iter().enumerate() {
            // Symbol has no glyph for the code of the euro sign.
            let text = match font {
                BuiltinFont::Symbol => "Quick caf\u{E9} 0123",
                _ => "Quick caf\u{E9} 0123 \u{20AC}",
            };
            ops.extend(text_at(PdfFontHandle::Builtin(font), 280.0 - 15.0 * i as f32, text));
        }
        doc.pages.push(PdfPage::new(Mm(210.0), Mm(297.0), ops));
        for subset in [true, false] {
            let opts = PdfSaveOptions { subset_fonts: subset, ..Default::default() };
            assert_verapdf(flavour, &doc, &opts, &format!("bundled-{flavour}-{subset}"));
        }
    }
}

#[test]
fn verapdf_accepts_subset_and_complete_fonts() {
    for (flavour, c) in [("1b", PdfConformance::A1B_2005_PDF_1_4), ("2b", PdfConformance::A2B_2011_PDF_1_7)] {
        for subset in [true, false] {
            let opts = PdfSaveOptions { subset_fonts: subset, ..Default::default() };
            assert_verapdf(flavour, &document(c.clone(), true), &opts, &format!("fonts-{flavour}-{subset}"));
        }
        let opts = PdfSaveOptions { optimize: false, ..Default::default() };
        assert_verapdf(flavour, &document(c.clone(), true), &opts, &format!("plain-{flavour}"));
    }
}

#[test]
fn verapdf_accepts_a1b_without_rgb() {
    let doc = document(PdfConformance::A1B_2005_PDF_1_4, false);
    assert_verapdf("1b", &doc, &PdfSaveOptions::default(), "a1b-gray");
}

#[test]
fn verapdf_accepts_a2b_with_transparency_and_an_alpha_image() {
    let mut doc = document(PdfConformance::A2B_2011_PDF_1_7, true);
    let gs = doc.add_graphics_state(ExtendedGraphicsState::default().with_current_fill_alpha(0.5));
    let rgba = RawImage {
        pixels: RawImageData::U8(vec![255, 0, 0, 128, 0, 255, 0, 255, 0, 0, 255, 255, 9, 9, 9, 0]),
        width: 2,
        height: 2,
        data_format: RawImageFormat::RGBA8,
        tag: Vec::new(),
        jpeg: None,
        interpolate: false,
    };
    let id = doc.add_image(&rgba);
    if let Some(page) = doc.pages.first_mut() {
        page.ops.insert(0, Op::LoadGraphicsState { gs });
        page.ops.push(Op::UseXobject { id, transform: XObjectTransform::default() });
    }
    assert_verapdf("2b", &doc, &PdfSaveOptions::default(), "a2b-alpha");
}

#[test]
fn verapdf_accepts_a_cmyk_only_a1b() {
    let mut doc = document(PdfConformance::A1B_2005_PDF_1_4, false);
    if let Some(page) = doc.pages.first_mut() {
        page.ops.extend(rect(300.0, Color::Cmyk(Cmyk::new(0.1, 0.2, 0.3, 0.4, None))));
    }
    assert_verapdf("1b", &doc, &PdfSaveOptions::default(), "a1b-cmyk");
}

#[test]
fn a_tagged_a_variant_claims_level_a() {
    for (conformance, part) in [
        (PdfConformance::A1A_2005_PDF_1_4, "1"),
        (PdfConformance::A2A_2011_PDF_1_7, "2"),
    ] {
        let mut doc = document(conformance.clone(), true);
        doc.structure.add(StructElement::new(StructRole::Document, None));
        let (bytes, warnings) = save(&doc);
        let text = xmp(&load(&bytes));
        assert!(text.contains(&format!("<pdfaid:part>{part}</pdfaid:part>")), "{text}");
        assert!(
            text.contains("<pdfaid:conformance>A</pdfaid:conformance>"),
            "{conformance:?}: {text}"
        );
        assert!(
            warnings.iter().all(|w| !w.msg.contains("level a")),
            "{conformance:?}: {warnings:#?}"
        );
    }
}
