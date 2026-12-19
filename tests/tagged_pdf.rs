//! Tagged PDF: the structure tree that `PdfDocument::structure` writes, read back with lopdf,
//! and a PDF/UA-1 + PDF/A-2b document that veraPDF checks when it is installed
//! (`PRINTPDF_VERAPDF=1` makes it required, as in tests/pdfa_output.rs).

use lopdf::{Dictionary, Document, Object};
use printpdf::*;

const FONT: &[u8] = include_bytes!("../examples/assets/fonts/RobotoMedium.ttf");

fn text(font: &FontId, x: f32, y: f32, size: f32, text: &str) -> Vec<Op> {
    vec![
        Op::StartTextSection,
        Op::SetTextCursor {
            pos: Point::new(Mm(x), Mm(y)),
        },
        Op::SetFont {
            font: PdfFontHandle::External(font.clone()),
            size: Pt(size),
        },
        Op::ShowText {
            items: vec![TextItem::Text(text.to_string())],
        },
        Op::EndTextSection,
    ]
}

fn tagged(id: StructId, ops: Vec<Op>) -> Vec<Op> {
    let mut out = vec![Op::BeginStructElement { id }];
    out.extend(ops);
    out.push(Op::EndStructElement);
    out
}

/// A heading, a paragraph, a figure with alternative text, a table with a header cell and a
/// page number as an artifact.
fn document() -> PdfDocument {
    let mut doc = PdfDocument::new("Tagged PDF test");
    doc.metadata.info.conformance = PdfConformance::A2B_2011_PDF_1_7;
    doc.metadata.info.author = "printpdf tests".to_string();
    let font = ParsedFont::from_bytes(FONT, 0, &mut Vec::new()).expect("font");
    let font = doc.add_font(&font);

    let s = &mut doc.structure;
    s.lang = Some("en-US".to_string());
    s.pdf_ua = true;
    let root = s.add(StructElement::new(StructRole::Document, None));
    let h1 = s.add(StructElement::new(StructRole::H1, Some(root)));
    let p = s.add(StructElement::new(StructRole::P, Some(root)));
    let figure = s.add(StructElement {
        bbox: Some(Rect::from_xywh(Pt(50.0), Pt(500.0), Pt(100.0), Pt(50.0))),
        ..StructElement::new(StructRole::Figure, Some(root)).with_alt("A grey box")
    });
    let table = s.add(StructElement::new(StructRole::Table, Some(root)));
    let row = s.add(StructElement::new(StructRole::TR, Some(table)));
    let th = s.add(StructElement {
        scope: Some(TableScope::Column),
        ..StructElement::new(StructRole::TH, Some(row))
    });
    let td = s.add(StructElement::new(StructRole::TD, Some(row)));

    let mut ops = Vec::new();
    ops.extend(tagged(
        h1,
        text(&font, 20.0, 270.0, 24.0, "A tagged document"),
    ));
    ops.extend(tagged(
        p,
        text(&font, 20.0, 250.0, 12.0, "Its text has a structure."),
    ));
    ops.extend(tagged(
        figure,
        vec![
            Op::SetFillColor {
                col: Color::Greyscale(Greyscale::new(0.5, None)),
            },
            Op::DrawRectangle {
                rectangle: Rect {
                    mode: Some(PaintMode::Fill),
                    ..Rect::from_xywh(Pt(50.0), Pt(500.0), Pt(100.0), Pt(50.0))
                },
            },
        ],
    ));
    ops.extend(tagged(th, text(&font, 20.0, 150.0, 12.0, "Header")));
    ops.extend(tagged(td, text(&font, 60.0, 150.0, 12.0, "Cell")));
    ops.push(Op::BeginArtifact);
    ops.extend(text(&font, 100.0, 10.0, 9.0, "1"));
    ops.push(Op::EndArtifact);
    doc.pages.push(PdfPage::new(Mm(210.0), Mm(297.0), ops));
    doc
}

fn save(doc: &PdfDocument) -> Vec<u8> {
    doc.save(&PdfSaveOptions::default(), &mut Vec::new())
}

fn dict<'a>(doc: &'a Document, object: &Object) -> &'a Dictionary {
    let id = object.as_reference().expect("a reference");
    doc.get_dictionary(id).expect("a dictionary")
}

fn role(dict: &Dictionary) -> String {
    String::from_utf8_lossy(dict.get(b"S").and_then(Object::as_name).expect("/S")).into_owned()
}

/// The roles of the element kids of `element`, in order.
fn kid_roles(doc: &Document, element: &Dictionary) -> Vec<String> {
    element
        .get(b"K")
        .and_then(Object::as_array)
        .expect("/K")
        .iter()
        .filter(|k| k.as_reference().is_ok())
        .map(|k| role(dict(doc, k)))
        .collect()
}

#[test]
fn the_structure_tree_follows_the_elements() {
    let bytes = save(&document());
    let doc = Document::load_mem(&bytes).expect("the file loads");
    let catalog = doc.catalog().expect("catalog");
    assert_eq!(
        catalog
            .get(b"MarkInfo")
            .and_then(Object::as_dict)
            .and_then(|m| m.get(b"Marked"))
            .and_then(Object::as_bool)
            .ok(),
        Some(true)
    );
    assert!(catalog.has(b"Lang"));
    let root = dict(
        &doc,
        catalog.get(b"StructTreeRoot").expect("/StructTreeRoot"),
    );
    let roots = root
        .get(b"K")
        .and_then(Object::as_array)
        .expect("root kids");
    assert_eq!(roots.len(), 1);
    let document = dict(&doc, roots.first().expect("the document element"));
    assert_eq!(role(document), "Document");
    assert_eq!(kid_roles(&doc, document), ["H1", "P", "Figure", "Table"]);

    // The figure has its alternative text and its box.
    let figure_ref = document.get(b"K").and_then(Object::as_array).expect("kids")[2].clone();
    let figure = dict(&doc, &figure_ref);
    assert!(figure.has(b"Alt"));
    let layout = figure.get(b"A").and_then(Object::as_dict).expect("/A");
    assert_eq!(
        layout.get(b"O").and_then(Object::as_name).ok(),
        Some(&b"Layout"[..])
    );

    // The header cell has its scope.
    let table_ref = document.get(b"K").and_then(Object::as_array).expect("kids")[3].clone();
    let table = dict(&doc, &table_ref);
    assert_eq!(kid_roles(&doc, table), ["TR"]);
    let row = dict(
        &doc,
        &table.get(b"K").and_then(Object::as_array).expect("kids")[0],
    );
    assert_eq!(kid_roles(&doc, row), ["TH", "TD"]);
    let th = dict(
        &doc,
        &row.get(b"K").and_then(Object::as_array).expect("kids")[0],
    );
    let a = th.get(b"A").and_then(Object::as_dict).expect("/A");
    assert_eq!(
        a.get(b"Scope").and_then(Object::as_name).ok(),
        Some(&b"Column"[..])
    );

    // The page refers to the parent tree, and its content has one MCID per piece.
    let (_, page_id) = doc.get_pages().into_iter().next().expect("a page");
    let page = doc.get_dictionary(page_id).expect("page");
    assert_eq!(
        page.get(b"StructParents").and_then(Object::as_i64).ok(),
        Some(0)
    );
    assert_eq!(
        page.get(b"Tabs").and_then(Object::as_name).ok(),
        Some(&b"S"[..])
    );
    let content =
        String::from_utf8_lossy(&doc.get_page_content(page_id).expect("content")).into_owned();
    // H1, P, Figure, TH and TD.
    for mcid in 0..5 {
        assert!(
            content.contains(&format!("/MCID {mcid}")),
            "MCID {mcid} in\n{content}"
        );
    }
    assert!(!content.contains("/MCID 5"));
    assert!(content.contains("/Artifact BMC"));

    // The XMP metadata claims PDF/UA-1 and declares the schema for PDF/A.
    let metadata = doc
        .get_object(
            catalog
                .get(b"Metadata")
                .and_then(Object::as_reference)
                .expect("/Metadata"),
        )
        .and_then(Object::as_stream)
        .expect("metadata stream");
    let xmp = String::from_utf8_lossy(&metadata.content).into_owned();
    assert!(xmp.contains("http://www.aiim.org/pdfua/ns/id/"), "{xmp}");
    assert!(xmp.contains("<pdfuaid:part>1</pdfuaid:part>"), "{xmp}");
}

#[test]
fn an_untagged_document_has_no_structure() {
    let mut doc = PdfDocument::new("Untagged");
    doc.pages.push(PdfPage::new(
        Mm(100.0),
        Mm(100.0),
        vec![Op::BeginArtifact, Op::AddLineBreak, Op::EndArtifact],
    ));
    let bytes = save(&doc);
    let parsed = Document::load_mem(&bytes).expect("the file loads");
    let catalog = parsed.catalog().expect("catalog");
    assert!(!catalog.has(b"StructTreeRoot"));
    assert!(!catalog.has(b"MarkInfo"));
}

fn verapdf(bytes: &[u8], flavour: &str) {
    let path = std::env::temp_dir().join(format!(
        "printpdf-tagged-{}-{flavour}.pdf",
        std::process::id()
    ));
    std::fs::write(&path, bytes).expect("write the temporary PDF");
    let output = std::process::Command::new("verapdf")
        .args(["--flavour", flavour, "--format", "text"])
        .arg(&path)
        .output();
    let _ = std::fs::remove_file(&path);
    match output {
        Ok(o) => assert!(
            o.status.success(),
            "veraPDF ({flavour}) rejects the tagged file:\n{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
        Err(_) => {
            assert!(
                std::env::var_os("PRINTPDF_VERAPDF").is_none(),
                "PRINTPDF_VERAPDF is set but verapdf cannot be run"
            );
            eprintln!("verapdf is not installed; skipping");
        }
    }
}

#[test]
fn verapdf_accepts_the_tagged_document_as_pdf_ua_1_and_pdfa_2b() {
    let bytes = save(&document());
    verapdf(&bytes, "ua1");
    verapdf(&bytes, "2b");
}
