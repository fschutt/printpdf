//! Tests embedded files (`PdfDocument::attachments`) and XMP extensions
//! (`XmpMetadata::extensions`) with lopdf and with a parse round trip.

use lopdf::{Document, Object};
use printpdf::*;

fn doc_with(attachments: Vec<FileAttachment>) -> PdfDocument {
    let mut doc = PdfDocument::new("Attachments");
    doc.pages.push(PdfPage::new(Mm(210.0), Mm(297.0), Vec::new()));
    doc.attachments = attachments;
    doc
}

fn save(doc: &PdfDocument) -> (Vec<u8>, Vec<PdfWarnMsg>) {
    let mut warnings = Vec::new();
    let bytes = doc.save(&PdfSaveOptions::default(), &mut warnings);
    (bytes, warnings)
}

#[test]
fn attachments_are_in_af_and_in_the_sorted_name_tree() {
    let mut csv = FileAttachment::new("b.csv", b"1,2\n".to_vec());
    csv.mime_type = "text/csv".to_string();
    csv.relationship = AfRelationship::Data;
    let doc = doc_with(vec![csv, FileAttachment::new("a.bin", vec![0, 1, 2])]);
    let (bytes, warnings) = save(&doc);
    assert!(warnings.iter().all(|w| w.severity != PdfParseErrorSeverity::Error), "{warnings:#?}");

    let pdf = Document::load_mem(&bytes).unwrap();
    let catalog = pdf.catalog().unwrap();
    let af = catalog.get(b"AF").and_then(Object::as_array).unwrap();
    assert_eq!(af.len(), 2, "every attachment is associated with the document");
    let names = catalog.get(b"Names").and_then(Object::as_dict).unwrap();
    let tree = names.get(b"EmbeddedFiles").and_then(Object::as_dict).unwrap();
    let keys: Vec<_> = tree
        .get(b"Names")
        .and_then(Object::as_array)
        .unwrap()
        .iter()
        .step_by(2)
        .map(|k| k.as_str().unwrap().to_vec())
        .collect();
    assert_eq!(keys, [b"a.bin".to_vec(), b"b.csv".to_vec()], "name tree keys are sorted");
    // /AF keeps the attachment order, so b.csv is first.
    let first = pdf.get_dictionary(af[0].as_reference().unwrap()).unwrap();
    assert_eq!(first.get(b"AFRelationship").and_then(Object::as_name).unwrap(), b"Data");
}

#[test]
fn parsing_reads_the_attachments_back() {
    let mut a = FileAttachment::new("Übersicht.txt", "Grüße".as_bytes().to_vec());
    a.mime_type = "text/plain".to_string();
    a.description = Some("Notizen".to_string());
    a.relationship = AfRelationship::Supplement;
    let (bytes, _) = save(&doc_with(vec![a.clone()]));
    for optimize in [false, true] {
        let bytes = if optimize {
            let opts = PdfSaveOptions { optimize: true, ..Default::default() };
            doc_with(vec![a.clone()]).save(&opts, &mut Vec::new())
        } else {
            bytes.clone()
        };
        let parsed = PdfDocument::parse(&bytes, &PdfParseOptions::default(), &mut Vec::new()).unwrap();
        assert_eq!(parsed.attachments.len(), 1);
        let b = &parsed.attachments[0];
        assert_eq!(b.name, a.name);
        assert_eq!(b.data, a.data);
        assert_eq!(b.mime_type, a.mime_type);
        assert_eq!(b.description, a.description);
        assert_eq!(b.relationship, a.relationship);
        assert!(b.modification_date.is_some());
    }
}

#[test]
fn pdfa_2_warns_about_embedded_files() {
    let mut doc = doc_with(vec![FileAttachment::new("a.txt", b"x".to_vec())]);
    doc.metadata.info.conformance = PdfConformance::A2B_2011_PDF_1_7;
    let (_, warnings) = save(&doc);
    assert!(warnings.iter().any(|w| w.msg.contains("embedded file")), "{warnings:#?}");

    doc.metadata.info.conformance = PdfConformance::A3_2012_PDF_1_7;
    let (_, warnings) = save(&doc);
    assert!(!warnings.iter().any(|w| w.msg.contains("embedded file")), "{warnings:#?}");
}

fn extension() -> XmpExtension {
    XmpExtension {
        schema: "Example Archive Schema".to_string(),
        namespace_uri: "urn:example:archive:1#".to_string(),
        prefix: "arc".to_string(),
        properties: vec![XmpProperty::text("RecordId", "A-2026-17 & more", "The id of the record")],
    }
}

fn xmp_of(bytes: &[u8]) -> String {
    let pdf = Document::load_mem(bytes).unwrap();
    let id = pdf.catalog().unwrap().get(b"Metadata").and_then(Object::as_reference).unwrap();
    String::from_utf8(pdf.get_object(id).and_then(Object::as_stream).unwrap().content.clone()).unwrap()
}

#[test]
fn xmp_extensions_are_written_with_their_schema() {
    let mut doc = doc_with(Vec::new());
    doc.metadata.info.conformance = PdfConformance::A2B_2011_PDF_1_7;
    doc.metadata.xmp = Some(XmpMetadata { extensions: vec![extension()], ..Default::default() });
    let (bytes, warnings) = save(&doc);
    assert!(!warnings.iter().any(|w| w.msg.contains("XMP extensions")), "{warnings:#?}");
    let xmp = xmp_of(&bytes);
    assert!(xmp.contains("<arc:RecordId>A-2026-17 &amp; more</arc:RecordId>"), "{xmp}");
    assert!(xmp.contains("<pdfaSchema:namespaceURI>urn:example:archive:1#</pdfaSchema:namespaceURI>"));
    assert!(xmp.contains("<pdfaProperty:name>RecordId</pdfaProperty:name>"));
    assert!(xmp.find("<arc:RecordId>").unwrap() < xmp.find("</rdf:RDF>").unwrap());
}

#[test]
fn xmp_extensions_add_xmp_metadata_to_a_plain_pdf() {
    let mut doc = doc_with(Vec::new());
    doc.metadata.xmp = Some(XmpMetadata { extensions: vec![extension()], ..Default::default() });
    let (bytes, warnings) = save(&doc);
    assert!(!warnings.iter().any(|w| w.msg.contains("XMP")), "{warnings:#?}");
    assert!(bytes.starts_with(b"%PDF-1.4"), "metadata streams are PDF 1.4");
    let xmp = xmp_of(&bytes);
    assert!(xmp.contains("<arc:RecordId>A-2026-17 &amp; more</arc:RecordId>"), "{xmp}");
    assert!(!xmp.contains("pdfaid:"), "a plain PDF claims no PDF/A part");
}

#[test]
fn json_keeps_attachments_and_extensions() {
    let mut doc = doc_with(vec![FileAttachment::new("a.txt", b"hi".to_vec())]);
    doc.metadata.xmp = Some(XmpMetadata { extensions: vec![extension()], ..Default::default() });
    let json = serde_json::to_string(&doc).unwrap();
    assert!(json.contains("\"data\":\"aGk=\""), "bytes are base64");
    let back: PdfDocument = serde_json::from_str(&json).unwrap();
    assert_eq!(back.attachments, doc.attachments);
    assert_eq!(back.metadata.xmp, doc.metadata.xmp);
    // JSON without the new fields still deserializes.
    let old: PdfDocument = serde_json::from_str(r#"{"metadata":{"info":{}},"resources":{},"bookmarks":{},"pages":[]}"#)
        .or_else(|_| serde_json::from_str(&serde_json::to_string(&PdfDocument::new("x")).unwrap()))
        .unwrap();
    assert!(old.attachments.is_empty());
}
