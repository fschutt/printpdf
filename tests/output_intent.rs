//! The output intent of PDF/X files and of PDF/A files that use only CMYK.
//!
//! The tests cover a profile of the document and a missing profile. See `OutputIntent` for the
//! rules.

use lopdf::{Dictionary, Document, Object};
use printpdf::*;

/// Stands in for an ICC file: printpdf embeds the bytes as they are.
const OWN_PROFILE: &[u8] = b"the bytes of a CMYK profile of the caller";

/// A CMYK ICC profile with a header and an empty tag table. The preflight reads only the header
/// and accepts it. It stands in for the profile of a print condition.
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

fn page_with(color: Color) -> PdfPage {
    let rectangle = Rect {
        mode: Some(PaintMode::Fill),
        ..Rect::from_xywh(Pt(50.0), Pt(400.0), Pt(100.0), Pt(50.0))
    };
    PdfPage::new(
        Mm(210.0),
        Mm(297.0),
        vec![Op::SetFillColor { col: color }, Op::DrawRectangle { rectangle }],
    )
}

fn cmyk() -> Color {
    Color::Cmyk(Cmyk::new(0.1, 0.2, 0.3, 0.4, None))
}

fn rgb() -> Color {
    Color::Rgb(Rgb::new(0.9, 0.2, 0.1, None))
}

fn document(conformance: PdfConformance, color: Color) -> PdfDocument {
    let mut doc = PdfDocument::new("Output intent test");
    doc.metadata.info.conformance = conformance;
    doc.pages.push(page_with(color));
    doc
}

fn with_own_profile(mut doc: PdfDocument) -> PdfDocument {
    doc.metadata.info.output_intent = Some(
        OutputIntent::new(IccProfile::new(OWN_PROFILE.to_vec(), IccProfileType::Cmyk), "OWN39")
            .with_info("The print condition of the caller"),
    );
    doc
}

fn save(doc: &PdfDocument) -> (Document, Vec<PdfWarnMsg>) {
    let mut warnings = Vec::new();
    let bytes = doc.save(&PdfSaveOptions::default(), &mut warnings);
    (Document::load_mem(&bytes).expect("the file loads"), warnings)
}

/// The output intents of the catalog.
fn intents(doc: &Document) -> Vec<Dictionary> {
    let root = doc
        .trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .expect("root");
    let catalog = doc.get_dictionary(root).expect("catalog");
    match catalog.get(b"OutputIntents").and_then(Object::as_array) {
        Ok(intents) => intents
            .iter()
            .map(|i| i.as_dict().expect("an intent is a dictionary").clone())
            .collect(),
        Err(_) => Vec::new(),
    }
}

fn text(intent: &Dictionary, key: &[u8]) -> String {
    let bytes = intent
        .get(key)
        .and_then(Object::as_str)
        .unwrap_or_else(|_| panic!("{} is a string", String::from_utf8_lossy(key)));
    String::from_utf8_lossy(bytes).into_owned()
}

/// The profile stream of an intent: its `/N` and its decoded bytes.
fn profile(doc: &Document, intent: &Dictionary) -> (i64, Vec<u8>, Dictionary) {
    let id = intent
        .get(b"DestOutputProfile")
        .and_then(Object::as_reference)
        .expect("the intent names a profile");
    let stream = doc.get_object(id).and_then(Object::as_stream).expect("stream");
    let n = stream.dict.get(b"N").and_then(Object::as_i64).expect("N");
    (n, stream.decompressed_content().expect("bytes"), stream.dict.clone())
}

fn errors(warnings: &[PdfWarnMsg]) -> Vec<&PdfWarnMsg> {
    warnings
        .iter()
        .filter(|w| w.severity == PdfParseErrorSeverity::Error)
        .collect()
}

fn name_of<'a>(dict: &'a Dictionary, key: &[u8]) -> Option<&'a [u8]> {
    dict.get(key).ok().and_then(|o| o.as_name().ok())
}

const PDFX: [PdfConformance; 4] = [
    PdfConformance::X1A_2001_PDF_1_3,
    PdfConformance::X3_2002_PDF_1_3,
    PdfConformance::X4_2010_PDF_1_4,
    PdfConformance::X5G_2010_PDF_1_6,
];

// --- the profile of the document ------------------------------------------------------------

#[test]
fn the_profile_of_the_document_is_the_output_intent_of_pdfx() {
    for conformance in PDFX {
        let (loaded, warnings) = save(&with_own_profile(document(conformance.clone(), cmyk())));
        assert_eq!(errors(&warnings), Vec::<&PdfWarnMsg>::new(), "{conformance:?}");
        let intents = intents(&loaded);
        assert_eq!(intents.len(), 1, "{conformance:?}");
        let intent = &intents[0];
        assert_eq!(name_of(intent, b"S"), Some(&b"GTS_PDFX"[..]));
        assert_eq!(text(intent, b"OutputConditionIdentifier"), "OWN39");
        assert_eq!(text(intent, b"Info"), "The print condition of the caller");
        assert!(intent.get(b"License").is_err(), "the license is the one of the bundled profile");
        let (n, bytes, dict) = profile(&loaded, intent);
        assert_eq!(n, 4);
        assert_eq!(bytes, OWN_PROFILE);
        assert!(dict.get(b"Alternate").is_err(), "an output intent profile has no /Alternate");
    }
}

#[test]
fn the_profile_of_the_document_is_the_output_intent_of_cmyk_only_pdfa() {
    for conformance in [PdfConformance::A1B_2005_PDF_1_4, PdfConformance::A2B_2011_PDF_1_7] {
        let (loaded, warnings) = save(&with_own_profile(document(conformance.clone(), cmyk())));
        assert_eq!(errors(&warnings), Vec::<&PdfWarnMsg>::new(), "{conformance:?}");
        let intents = intents(&loaded);
        assert_eq!(intents.len(), 1, "{conformance:?}");
        assert_eq!(name_of(&intents[0], b"S"), Some(&b"GTS_PDFA1"[..]));
        assert_eq!(text(&intents[0], b"OutputConditionIdentifier"), "OWN39");
        let (n, bytes, _) = profile(&loaded, &intents[0]);
        assert_eq!((n, bytes.as_slice()), (4, OWN_PROFILE));
    }
}

/// A CMYK profile of the caller passes the preflight of PDF/X-3 and of PDF/A-2b.
#[test]
fn a_profile_of_the_caller_passes_the_preflight() {
    use printpdf::preflight::{PreflightProfile, Severity};

    let icc = header_only_cmyk_profile();
    for (conformance, profile) in [
        (PdfConformance::X3_2002_PDF_1_3, PreflightProfile::PdfX3_2002),
        (PdfConformance::A2B_2011_PDF_1_7, PreflightProfile::PdfA2b),
    ] {
        let mut doc = document(conformance.clone(), cmyk());
        doc.metadata.info.output_intent =
            Some(OutputIntent::new(IccProfile::new(icc.clone(), IccProfileType::Cmyk), "OWN39"));
        let report = doc.preflight(profile);
        let found: Vec<_> = report
            .findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
            .collect();
        assert!(found.is_empty(), "{conformance:?}: {found:#?}");
    }
}

#[test]
fn a_custom_conformance_with_an_icc_profile_gets_the_profile_of_the_document() {
    let custom = PdfConformance::Custom(CustomPdfConformance {
        requires_icc_profile: true,
        ..Default::default()
    });
    let (loaded, warnings) = save(&with_own_profile(document(custom, cmyk())));
    assert_eq!(errors(&warnings), Vec::<&PdfWarnMsg>::new());
    let intents = intents(&loaded);
    assert_eq!(intents.len(), 1);
    assert_eq!(name_of(&intents[0], b"S"), Some(&b"GTS_PDFX"[..]));
}

#[test]
fn the_text_of_an_intent_may_be_any_unicode() {
    let mut doc = with_own_profile(document(PdfConformance::X3_2002_PDF_1_3, cmyk()));
    if let Some(intent) = doc.metadata.info.output_intent.as_mut() {
        intent.info = "Papier \u{201E}Hochgl\u{E4}nzend\u{201C}".to_string();
    }
    let (loaded, _) = save(&doc);
    let intents = intents(&loaded);
    let info = intents[0].get(b"Info").and_then(Object::as_str).expect("info");
    assert_eq!(info.get(..2), Some(&[0xFE, 0xFF][..]), "UTF-16BE with a byte order mark");
}

#[test]
fn the_output_intent_of_a_document_is_part_of_its_json() {
    let doc = with_own_profile(document(PdfConformance::X3_2002_PDF_1_3, cmyk()));
    let json = serde_json::to_string(&doc.metadata.info).expect("json");
    assert!(json.contains("\"outputIntent\""), "{json}");
    let back: PdfDocumentInfo = serde_json::from_str(&json).expect("the json reads back");
    assert_eq!(back.output_intent, doc.metadata.info.output_intent);

    // Without an output intent the key is left out, and JSON without the key still reads.
    let plain = document(PdfConformance::X3_2002_PDF_1_3, cmyk());
    let json = serde_json::to_string(&plain.metadata.info).expect("json");
    assert!(!json.contains("outputIntent"), "{json}");
    let back: PdfDocumentInfo = serde_json::from_str(&json).expect("the json reads back");
    assert_eq!(back.output_intent, None);
}

// --- RGB and gray documents need no CMYK profile ---------------------------------------------

#[test]
fn an_rgb_pdfa2_file_needs_no_cmyk_profile() {
    let (loaded, warnings) = save(&document(PdfConformance::A2B_2011_PDF_1_7, rgb()));
    assert_eq!(errors(&warnings), Vec::<&PdfWarnMsg>::new());
    assert!(
        warnings.iter().all(|w| !w.msg.contains("output_intent")),
        "{warnings:#?}"
    );
    let intents = intents(&loaded);
    assert_eq!(intents.len(), 1);
    assert_eq!(name_of(&intents[0], b"S"), Some(&b"GTS_PDFA1"[..]));
    assert_eq!(text(&intents[0], b"OutputConditionIdentifier"), "sRGB");
    let (n, bytes, _) = profile(&loaded, &intents[0]);
    assert_eq!(n, 3);
    assert_eq!(bytes.get(16..20), Some(&b"RGB "[..]));
}

#[test]
fn a_profile_of_the_document_does_not_replace_the_srgb_profile_of_rgb_pdfa() {
    let (loaded, warnings) = save(&with_own_profile(document(PdfConformance::A2B_2011_PDF_1_7, rgb())));
    assert_eq!(errors(&warnings), Vec::<&PdfWarnMsg>::new());
    let intents = intents(&loaded);
    assert_eq!(text(&intents[0], b"OutputConditionIdentifier"), "sRGB");
}

#[test]
fn a_document_without_a_standard_has_no_output_intent_and_no_error() {
    let (loaded, warnings) = save(&document(PdfConformance::default(), cmyk()));
    assert_eq!(errors(&warnings), Vec::<&PdfWarnMsg>::new());
    assert!(intents(&loaded).is_empty());
}

// --- no profile: the save reports an error ---------------------------------------------------

#[test]
fn pdfx_without_a_profile_reports_it() {
    for conformance in PDFX {
        let (loaded, warnings) = save(&document(conformance.clone(), cmyk()));
        let errors = errors(&warnings);
        assert_eq!(errors.len(), 1, "{conformance:?}: {warnings:#?}");
        assert!(errors[0].msg.contains("no output intent"), "{}", errors[0].msg);
        assert!(errors[0].msg.contains("PdfDocumentInfo::output_intent"), "{}", errors[0].msg);
        assert!(intents(&loaded).is_empty(), "{conformance:?}");
    }
}

#[test]
fn a_custom_conformance_with_an_icc_profile_without_a_profile_reports_it() {
    let custom = PdfConformance::Custom(CustomPdfConformance {
        requires_icc_profile: true,
        ..Default::default()
    });
    let (loaded, warnings) = save(&document(custom, cmyk()));
    assert_eq!(errors(&warnings).len(), 1, "{warnings:#?}");
    assert!(intents(&loaded).is_empty());
}

#[test]
fn cmyk_only_pdfa_without_a_profile_reports_it_and_keeps_the_srgb_intent() {
    for conformance in [PdfConformance::A1B_2005_PDF_1_4, PdfConformance::A2B_2011_PDF_1_7] {
        let (loaded, warnings) = save(&document(conformance.clone(), cmyk()));
        let errors = errors(&warnings);
        assert_eq!(errors.len(), 1, "{conformance:?}: {warnings:#?}");
        assert!(errors[0].msg.contains("DeviceCMYK"), "{}", errors[0].msg);
        assert!(errors[0].msg.contains("PdfDocumentInfo::output_intent"), "{}", errors[0].msg);
        // The file keeps the sRGB output intent that every PDF/A file has.
        let intents = intents(&loaded);
        assert_eq!(intents.len(), 1);
        assert_eq!(profile(&loaded, &intents[0]).0, 3);
    }
}

#[test]
fn files_without_cmyk_have_no_error_but_pdfx() {
    for conformance in PDFX {
        let gray = Color::Greyscale(Greyscale::new(0.5, None));
        let (_, warnings) = save(&document(conformance.clone(), gray));
        // PDF/X needs a CMYK profile whatever the content is.
        assert_eq!(errors(&warnings).len(), 1, "{conformance:?}");
    }
    let gray = Color::Greyscale(Greyscale::new(0.5, None));
    let (_, warnings) = save(&document(PdfConformance::A2B_2011_PDF_1_7, gray));
    assert_eq!(errors(&warnings), Vec::<&PdfWarnMsg>::new());
}

#[test]
fn the_message_names_the_setter_and_where_a_profile_comes_from() {
    let (_, warnings) = save(&document(PdfConformance::X3_2002_PDF_1_3, cmyk()));
    let message = &errors(&warnings)[0].msg;
    assert!(message.starts_with("PDF/X-3:2002: "), "{message}");
    assert!(
        message.contains("Set PdfDocumentInfo::output_intent")
            && message.contains("The printing company supplies it")
            && message.contains("eci.org"),
        "{message}"
    );
}

#[test]
fn an_icc_range_has_one_pair_per_component() {
    // `/Range` is an array of 2*N numbers (N = /N), not always four pairs.
    for (icc_type, n) in [
        (IccProfileType::Greyscale, 1),
        (IccProfileType::Rgb, 3),
        (IccProfileType::Cmyk, 4),
    ] {
        let mut doc = PdfDocument::new("Range");
        doc.metadata.info.conformance = PdfConformance::Custom(CustomPdfConformance {
            requires_icc_profile: true,
            ..Default::default()
        });
        doc.metadata.info.output_intent = Some(OutputIntent::new(
            IccProfile::new(OWN_PROFILE.to_vec(), icc_type).with_range(true),
            "TEST",
        ));
        doc.pages.push(page_with(cmyk()));
        let (loaded, warnings) = save(&doc);
        assert_eq!(errors(&warnings), Vec::<&PdfWarnMsg>::new());
        let intents = intents(&loaded);
        let (_, _, dict) = profile(&loaded, &intents[0]);
        let range = dict.get(b"Range").and_then(Object::as_array).expect("/Range");
        assert_eq!(range.len(), 2 * n as usize, "{icc_type:?}");
        for pair in range.chunks(2) {
            assert_eq!(pair[0].as_float().ok(), Some(0.0));
            assert_eq!(pair[1].as_float().ok(), Some(1.0));
        }
    }
}
