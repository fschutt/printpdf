#![cfg(feature = "invoice")]
//! Tests `PdfDocument::add_einvoice_attachment` by reading the output with
//! lopdf instead of printpdf's own parser.
//!
//! - The CI job `einvoice-validation` runs veraPDF, Mustang and KoSIT on the `einvoice` example.
//! - veraPDF also runs here when it is on the PATH; `PRINTPDF_VERAPDF=1` makes it required.

use lopdf::{Dictionary, Document, Object};
use printpdf::*;

const FONT: &[u8] = include_bytes!("../examples/assets/fonts/RobotoMedium.ttf");
const EN16931_XML: &[u8] = include_bytes!("assets/einvoice/en16931-cii.xml");
const XRECHNUNG_XML: &[u8] = include_bytes!("assets/einvoice/xrechnung-cii.xml");
const ORDER_X_XML: &[u8] = include_bytes!("assets/einvoice/order-x-basic.xml");

/// Returns one page of text in an embedded font, as PDF/A requires.
fn document() -> PdfDocument {
    let mut doc = PdfDocument::new("Rechnung RE-2026-0042");
    let font = ParsedFont::from_bytes(FONT, 0, &mut Vec::new()).expect("font");
    let font_id = doc.add_font(&font);
    let ops = vec![
        Op::StartTextSection,
        Op::SetTextCursor { pos: Point::new(Mm(20.0), Mm(270.0)) },
        Op::SetFont { font: PdfFontHandle::External(font_id), size: Pt(14.0) },
        Op::ShowText { items: vec![TextItem::Text("Rechnung RE-2026-0042, 1.428,00 EUR".to_string())] },
        Op::EndTextSection,
    ];
    doc.pages.push(PdfPage::new(Mm(210.0), Mm(297.0), ops));
    doc
}

fn save_format(xml: &[u8], format: &EInvoiceFormat, opts: &PdfSaveOptions) -> (Vec<u8>, Vec<PdfWarnMsg>) {
    let mut doc = document();
    doc.add_einvoice_attachment(xml.to_vec(), format).expect("UTF-8 XML");
    let mut warnings = Vec::new();
    let bytes = doc.save(opts, &mut warnings);
    (bytes, warnings)
}

fn save_with(xml: &[u8], options: &FacturXOptions, opts: &PdfSaveOptions) -> (Vec<u8>, Vec<PdfWarnMsg>) {
    save_format(xml, &EInvoiceFormat::FacturX(options.clone()), opts)
}

fn order_x() -> EInvoiceFormat {
    EInvoiceFormat::Custom(CustomEInvoice::order_x(OrderXProfile::Basic, OrderXDocumentType::Order))
}

fn save(xml: &[u8], profile: FacturXProfile) -> (Vec<u8>, Vec<PdfWarnMsg>) {
    save_with(xml, &FacturXOptions::new(profile), &PdfSaveOptions::default())
}

fn dict<'a>(doc: &'a Document, object: &'a Object) -> &'a Dictionary {
    match object {
        Object::Reference(id) => doc.get_dictionary(*id).expect("referenced dictionary"),
        Object::Dictionary(d) => d,
        other => panic!("not a dictionary: {other:?}"),
    }
}

fn name(object: &Object) -> &[u8] {
    object.as_name().expect("a name")
}

fn text(object: &Object) -> String {
    String::from_utf8(object.as_str().expect("a string").to_vec()).expect("UTF-8")
}

/// Checks the attachment, catalog entries and XMP of one e-invoice.
fn check_container(bytes: &[u8], xml: &[u8], file_name: &str, relationship: &[u8], level: &str, version: &str) {
    assert!(bytes.starts_with(b"%PDF-1.7"), "PDF/A-3 is based on PDF 1.7");
    let doc = Document::load_mem(bytes).expect("lopdf reads the file");
    let catalog = doc.catalog().expect("catalog");

    // The catalog /AF associates the file with the document.
    let af = catalog.get(b"AF").and_then(Object::as_array).expect("/AF in the catalog");
    assert_eq!(af.len(), 1);
    let filespec = dict(&doc, &af[0]);
    assert_eq!(name(filespec.get(b"Type").unwrap()), b"Filespec");
    assert_eq!(text(filespec.get(b"F").unwrap()), file_name);
    assert_eq!(text(filespec.get(b"UF").unwrap()), file_name);
    assert_eq!(name(filespec.get(b"AFRelationship").unwrap()), relationship);

    // Embedded file stream with MIME type, size, date and the unchanged bytes.
    let ef = dict(&doc, filespec.get(b"EF").unwrap());
    let stream_id = ef.get(b"F").and_then(Object::as_reference).expect("/EF /F");
    let stream = doc.get_object(stream_id).and_then(Object::as_stream).expect("embedded file stream");
    assert_eq!(name(stream.dict.get(b"Type").unwrap()), b"EmbeddedFile");
    assert_eq!(name(stream.dict.get(b"Subtype").unwrap()), b"text/xml");
    let params = dict(&doc, stream.dict.get(b"Params").unwrap());
    assert_eq!(params.get(b"Size").and_then(Object::as_i64).unwrap(), xml.len() as i64);
    assert!(text(params.get(b"ModDate").unwrap()).starts_with("D:"));
    let content = stream.decompressed_content().unwrap_or_else(|_| stream.content.clone());
    assert_eq!(content, xml, "the embedded XML is the XML that went in");

    // The /EmbeddedFiles name tree lists the same file specification.
    let names = dict(&doc, catalog.get(b"Names").expect("/Names"));
    let embedded = dict(&doc, names.get(b"EmbeddedFiles").expect("/EmbeddedFiles"));
    let entries = embedded.get(b"Names").and_then(Object::as_array).expect("/Names array");
    assert_eq!(text(&entries[0]), file_name);
    assert_eq!(entries[1], af[0]);

    // XMP with PDF/A-3b identification, fx properties and their extension schema.
    let metadata_id = catalog.get(b"Metadata").and_then(Object::as_reference).expect("/Metadata");
    let metadata = doc.get_object(metadata_id).and_then(Object::as_stream).expect("XMP stream");
    assert!(metadata.dict.get(b"Filter").is_err(), "PDF/A: the XMP stream is not compressed");
    let xmp = String::from_utf8(metadata.content.clone()).expect("XMP is UTF-8");
    for expected in [
        "<pdfaid:part>3</pdfaid:part>".to_string(),
        "<pdfaid:conformance>B</pdfaid:conformance>".to_string(),
        "<pdfaSchema:namespaceURI>urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#</pdfaSchema:namespaceURI>".to_string(),
        "<pdfaSchema:prefix>fx</pdfaSchema:prefix>".to_string(),
        "<fx:DocumentType>INVOICE</fx:DocumentType>".to_string(),
        format!("<fx:DocumentFileName>{file_name}</fx:DocumentFileName>"),
        format!("<fx:Version>{version}</fx:Version>"),
        format!("<fx:ConformanceLevel>{level}</fx:ConformanceLevel>"),
    ] {
        assert!(xmp.contains(&expected), "XMP lacks {expected}:\n{xmp}");
    }
    let end = xmp.find("</rdf:RDF>").expect("</rdf:RDF>");
    assert!(xmp.find("<fx:ConformanceLevel>").unwrap() < end, "the fx properties are inside rdf:RDF");
}

fn assert_no_errors(warnings: &[PdfWarnMsg]) {
    let errors: Vec<_> = warnings.iter().filter(|w| w.severity == PdfParseErrorSeverity::Error).collect();
    assert!(errors.is_empty(), "{errors:#?}");
}

#[test]
fn en16931_is_factur_x_xml_alternative() {
    let (bytes, warnings) = save(EN16931_XML, FacturXProfile::En16931);
    assert_no_errors(&warnings);
    check_container(&bytes, EN16931_XML, "factur-x.xml", b"Alternative", "EN 16931", "1.0");
}

#[test]
fn xrechnung_is_xrechnung_xml_with_its_version() {
    let (bytes, warnings) = save(XRECHNUNG_XML, FacturXProfile::XRechnung);
    assert_no_errors(&warnings);
    check_container(&bytes, XRECHNUNG_XML, "xrechnung.xml", b"Alternative", "XRECHNUNG", "3.0");
}

#[test]
fn minimum_defaults_to_data_and_the_relationship_can_be_set() {
    let (bytes, _) = save(EN16931_XML, FacturXProfile::Minimum);
    check_container(&bytes, EN16931_XML, "factur-x.xml", b"Data", "MINIMUM", "1.0");

    let mut options = FacturXOptions::new(FacturXProfile::Extended);
    options.relationship = AfRelationship::Source;
    let (bytes, _) = save_with(EN16931_XML, &options, &PdfSaveOptions::default());
    check_container(&bytes, EN16931_XML, "factur-x.xml", b"Source", "EXTENDED", "1.0");
}

#[test]
fn compressed_output_keeps_the_xml_and_the_xmp_readable() {
    let opts = PdfSaveOptions { optimize: true, ..Default::default() };
    let (bytes, _) = save_with(XRECHNUNG_XML, &FacturXOptions::new(FacturXProfile::XRechnung), &opts);
    check_container(&bytes, XRECHNUNG_XML, "xrechnung.xml", b"Alternative", "XRECHNUNG", "3.0");
}

#[test]
fn the_options_are_written_as_given() {
    let mut options = FacturXOptions::new(FacturXProfile::XRechnung);
    options.version = "3.0.2".to_string();
    options.description = Some("Rechnung RE-2026-0042".to_string());
    let (bytes, _) = save_with(XRECHNUNG_XML, &options, &PdfSaveOptions::default());
    check_container(&bytes, XRECHNUNG_XML, "xrechnung.xml", b"Alternative", "XRECHNUNG", "3.0.2");
    let doc = Document::load_mem(&bytes).unwrap();
    let catalog = doc.catalog().unwrap();
    let af = catalog.get(b"AF").and_then(Object::as_array).unwrap();
    assert_eq!(text(dict(&doc, &af[0]).get(b"Desc").unwrap()), "Rechnung RE-2026-0042");
}

#[test]
fn parsing_reads_the_xml_back() {
    let (bytes, _) = save(XRECHNUNG_XML, FacturXProfile::XRechnung);
    let parsed = PdfDocument::parse(&bytes, &PdfParseOptions::default(), &mut Vec::new()).expect("parse");
    assert_eq!(parsed.attachments.len(), 1);
    let a = &parsed.attachments[0];
    assert_eq!((a.name.as_str(), a.mime_type.as_str(), a.relationship), ("xrechnung.xml", "text/xml", AfRelationship::Alternative));
    assert_eq!(a.data, XRECHNUNG_XML);
}

#[test]
fn order_x_is_order_x_xml_with_the_order_namespace() {
    let (bytes, warnings) = save_format(ORDER_X_XML, &order_x(), &PdfSaveOptions::default());
    assert_no_errors(&warnings);
    let doc = Document::load_mem(&bytes).expect("lopdf reads the file");
    let catalog = doc.catalog().expect("catalog");
    let af = catalog.get(b"AF").and_then(Object::as_array).expect("/AF in the catalog");
    let filespec = dict(&doc, &af[0]);
    assert_eq!(text(filespec.get(b"UF").unwrap()), "order-x.xml");
    assert_eq!(name(filespec.get(b"AFRelationship").unwrap()), b"Alternative");
    let metadata_id = catalog.get(b"Metadata").and_then(Object::as_reference).expect("/Metadata");
    let metadata = doc.get_object(metadata_id).and_then(Object::as_stream).expect("XMP stream");
    let xmp = String::from_utf8(metadata.content.clone()).expect("XMP is UTF-8");
    for expected in [
        "<pdfaid:part>3</pdfaid:part>",
        "<pdfaSchema:namespaceURI>urn:factur-x:pdfa:CrossIndustryDocument:1p0#</pdfaSchema:namespaceURI>",
        "<fx:DocumentType>ORDER</fx:DocumentType>",
        "<fx:DocumentFileName>order-x.xml</fx:DocumentFileName>",
        "<fx:Version>1.0</fx:Version>",
        "<fx:ConformanceLevel>BASIC</fx:ConformanceLevel>",
    ] {
        assert!(xmp.contains(expected), "XMP lacks {expected}:\n{xmp}");
    }
}

/// Runs veraPDF when installed, as tests/pdfa_output.rs does.
#[test]
fn verapdf_accepts_the_invoices_and_the_order_as_pdfa_3b() {
    for (xml, format, label) in [
        (EN16931_XML, EInvoiceFormat::factur_x(FacturXProfile::En16931), "en16931"),
        (XRECHNUNG_XML, EInvoiceFormat::factur_x(FacturXProfile::XRechnung), "xrechnung"),
        (ORDER_X_XML, order_x(), "order-x"),
    ] {
        let (bytes, _) = save_format(xml, &format, &PdfSaveOptions::default());
        let path = std::env::temp_dir().join(format!("printpdf-einvoice-{}-{label}.pdf", std::process::id()));
        std::fs::write(&path, &bytes).expect("write the temporary PDF");
        let output = std::process::Command::new("verapdf")
            .args(["--flavour", "3b", "--format", "text"])
            .arg(&path)
            .output();
        let _ = std::fs::remove_file(&path);
        match output {
            Ok(o) => assert!(
                o.status.success(),
                "veraPDF rejects the {label} file:\n{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            ),
            Err(_) => {
                assert!(std::env::var_os("PRINTPDF_VERAPDF").is_none(), "PRINTPDF_VERAPDF is set but verapdf cannot be run");
                eprintln!("verapdf is not installed; skipping");
                return;
            }
        }
    }
}
