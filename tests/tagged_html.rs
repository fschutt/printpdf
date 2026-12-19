#![cfg(feature = "html")]
//! `GeneratePdfOptions::tagged`: the structure tree that `from_html` builds from the HTML
//! elements, read back with lopdf, and a PDF/UA-1 file that veraPDF checks when it is
//! installed (`PRINTPDF_VERAPDF=1` makes it required).

use std::collections::BTreeMap;

use lopdf::{Dictionary, Document, Object};
use printpdf::*;

const FONT: &[u8] = include_bytes!("../examples/assets/fonts/RobotoMedium.ttf");

const HTML: &str = r#"<html lang="en-US">
<body style="font-family: Roboto; font-size: 12pt">
<h1>Tagged HTML</h1>
<p>A paragraph with <a href="https://example.com/">a link</a> in it.</p>
<ul><li>One</li><li>Two</li></ul>
<table>
<thead><tr><th>Name</th><th>Value</th></tr></thead>
<tbody><tr><th>Width</th><td>210</td></tr></tbody>
</table>
<p style="display: none">Hidden</p>
<div style="background-color: #eeeeee; border: 1px solid black">Boxed text</div>
</body>
</html>"#;

fn render(options: &GeneratePdfOptions) -> (PdfDocument, Vec<PdfWarnMsg>) {
    render_html(HTML, options)
}

fn render_html(html: &str, options: &GeneratePdfOptions) -> (PdfDocument, Vec<PdfWarnMsg>) {
    let mut fonts = BTreeMap::new();
    fonts.insert("Roboto".to_string(), Base64OrRaw::Raw(FONT.to_vec()));
    let mut warnings = Vec::new();
    let doc = PdfDocument::from_html(html, &BTreeMap::new(), &fonts, options, &mut warnings)
        .unwrap_or_else(|e| panic!("from_html failed: {e}"));
    (doc, warnings)
}

fn tagged_options() -> GeneratePdfOptions {
    GeneratePdfOptions {
        margin_top: Some(20.0),
        margin_right: Some(20.0),
        margin_bottom: Some(20.0),
        margin_left: Some(20.0),
        tagged: Some(true),
        ..Default::default()
    }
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

fn kids(element: &Dictionary) -> Vec<Object> {
    element
        .get(b"K")
        .and_then(Object::as_array)
        .cloned()
        .unwrap_or_default()
}

/// The element kids of `element` with their roles, in order.
fn elements<'a>(doc: &'a Document, element: &Dictionary) -> Vec<(String, &'a Dictionary)> {
    kids(element)
        .iter()
        .filter(|k| k.as_reference().is_ok())
        .map(|k| {
            let d = dict(doc, k);
            (role(d), d)
        })
        .collect()
}

fn roles(doc: &Document, element: &Dictionary) -> Vec<String> {
    elements(doc, element).into_iter().map(|(r, _)| r).collect()
}

fn child<'a>(doc: &'a Document, element: &Dictionary, wanted: &str, nth: usize) -> &'a Dictionary {
    elements(doc, element)
        .into_iter()
        .filter(|(r, _)| r == wanted)
        .nth(nth)
        .unwrap_or_else(|| panic!("no {wanted} #{nth} in {:?}", roles(doc, element)))
        .1
}

fn scope(cell: &Dictionary) -> Option<Vec<u8>> {
    let a = cell.get(b"A").and_then(Object::as_dict).ok()?;
    a.get(b"Scope").and_then(Object::as_name).ok().map(<[u8]>::to_vec)
}

#[test]
fn the_structure_tree_follows_the_html_elements() {
    let (doc, _) = render(&tagged_options());
    let bytes = save(&doc);
    let doc = Document::load_mem(&bytes).expect("the file loads");
    let catalog = doc.catalog().expect("catalog");
    assert_eq!(
        catalog.get(b"Lang").and_then(Object::as_str).ok(),
        Some(&b"en-US"[..])
    );
    let root = dict(&doc, catalog.get(b"StructTreeRoot").expect("/StructTreeRoot"));
    let top = roles(&doc, root);
    assert_eq!(top, ["Document"], "the roots");
    let document = child(&doc, root, "Document", 0);
    // The hidden paragraph has no content and is left out.
    assert_eq!(roles(&doc, document), ["H1", "P", "L", "Table", "Div"]);

    // The link is an element of its paragraph and holds the annotation.
    let p = child(&doc, document, "P", 0);
    let link = child(&doc, p, "Link", 0);
    let objr = kids(link)
        .into_iter()
        .find_map(|k| k.as_dict().ok().cloned())
        .expect("an object reference");
    assert_eq!(objr.get(b"Type").and_then(Object::as_name).ok(), Some(&b"OBJR"[..]));
    let annotation = dict(&doc, objr.get(b"Obj").expect("/Obj"));
    assert_eq!(
        annotation.get(b"Contents").and_then(Object::as_str).ok(),
        Some(&b"a link"[..])
    );
    assert!(annotation.has(b"StructParent"));

    // A list item is an LI with an LBody.
    let list = child(&doc, document, "L", 0);
    assert_eq!(roles(&doc, list), ["LI", "LI"]);
    assert_eq!(roles(&doc, child(&doc, list, "LI", 0)), ["LBody"]);

    // Header cells: in the head they head their column, beside a data cell their row.
    let table = child(&doc, document, "Table", 0);
    assert_eq!(roles(&doc, table), ["THead", "TBody"]);
    let head_row = child(&doc, child(&doc, table, "THead", 0), "TR", 0);
    assert_eq!(roles(&doc, head_row), ["TH", "TH"]);
    assert_eq!(scope(child(&doc, head_row, "TH", 0)).as_deref(), Some(&b"Column"[..]));
    let body_row = child(&doc, child(&doc, table, "TBody", 0), "TR", 0);
    assert_eq!(roles(&doc, body_row), ["TH", "TD"]);
    assert_eq!(scope(child(&doc, body_row, "TH", 0)).as_deref(), Some(&b"Row"[..]));

    // The background and the border of the box are artifacts.
    let (_, page_id) = doc.get_pages().into_iter().next().expect("a page");
    let content = String::from_utf8_lossy(&doc.get_page_content(page_id)).into_owned();
    assert!(content.contains("/Artifact BMC"), "{content}");
    assert!(content.contains("/MCID 0"), "{content}");
}

#[test]
fn languages_empty_cells_and_removed_links() {
    let html = r##"<html lang="en">
<body style="font-family: Roboto">
<div lang="de"><p lang="en">Hello</p><p>Hallo</p></div>
<table><tbody><tr><td>A</td><td></td><td>C</td></tr></tbody></table>
<p><a href="#nowhere">Nowhere</a></p>
</body>
</html>"##;
    let (doc, _) = render_html(html, &tagged_options());
    let bytes = save(&doc);
    let doc = Document::load_mem(&bytes).expect("the file loads");
    let catalog = doc.catalog().expect("catalog");
    let root = dict(&doc, catalog.get(b"StructTreeRoot").expect("/StructTreeRoot"));
    let document = child(&doc, root, "Document", 0);
    assert_eq!(roles(&doc, document), ["Div", "Table", "P"]);
    let lang = |d: &Dictionary| d.get(b"Lang").and_then(Object::as_str).ok().map(<[u8]>::to_vec);

    // An element in the document language inside one in another language says so.
    let div = child(&doc, document, "Div", 0);
    assert_eq!(lang(div).as_deref(), Some(&b"de"[..]));
    assert_eq!(lang(child(&doc, div, "P", 0)).as_deref(), Some(&b"en"[..]));
    assert_eq!(lang(child(&doc, div, "P", 1)), None);

    // The empty cell stays between its neighbours.
    let table = child(&doc, document, "Table", 0);
    let row = child(&doc, child(&doc, table, "TBody", 0), "TR", 0);
    let cells: Vec<usize> = elements(&doc, row).iter().map(|(_, d)| kids(d).len()).collect();
    assert_eq!(cells.len(), 3, "{cells:?}");
    assert!(cells[0] > 0 && cells[1] == 0 && cells[2] > 0, "{cells:?}");

    // A link to an id that no element has is removed, and so is its element.
    assert!(roles(&doc, child(&doc, document, "P", 0)).is_empty());
}

#[test]
fn an_untagged_render_has_no_structure() {
    let (doc, _) = render(&GeneratePdfOptions::default());
    assert!(doc.structure.is_empty());
    assert!(doc
        .pages
        .iter()
        .flat_map(|p| &p.ops)
        .all(|op| !matches!(op, Op::BeginStructElement { .. } | Op::BeginArtifact)));
}

#[test]
fn the_page_numbers_are_artifacts() {
    let (doc, _) = render(&GeneratePdfOptions {
        show_page_numbers: Some(true),
        ..tagged_options()
    });
    let ops = &doc.pages.first().expect("a page").ops;
    // Every text object is inside an element or an artifact.
    let mut depth = 0i32;
    let mut artifact_text = false;
    let mut artifact = false;
    for op in ops {
        match op {
            Op::BeginStructElement { .. } => depth += 1,
            Op::EndStructElement => depth -= 1,
            Op::BeginArtifact => artifact = true,
            Op::EndArtifact => artifact = false,
            Op::StartTextSection => {
                assert!(depth > 0 || artifact, "text outside the structure: {ops:#?}");
                artifact_text |= artifact;
            }
            _ => {}
        }
    }
    assert!(artifact_text, "the page number is an artifact");
}

fn verapdf(bytes: &[u8], flavour: &str) {
    let path = std::env::temp_dir().join(format!(
        "printpdf-tagged-html-{}-{flavour}.pdf",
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
            "veraPDF ({flavour}) rejects the tagged HTML file:\n{}{}",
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
fn verapdf_accepts_the_tagged_html_as_pdf_ua_1() {
    let (mut doc, _) = render(&tagged_options());
    doc.metadata.info.document_title = "Tagged HTML".to_string();
    doc.metadata.info.conformance = PdfConformance::A2B_2011_PDF_1_7;
    doc.structure.pdf_ua = true;
    let bytes = save(&doc);
    verapdf(&bytes, "ua1");
    verapdf(&bytes, "2b");
}

#[test]
fn the_pdf_ua_preflight_finds_no_problem_in_the_tagged_html() {
    use printpdf::preflight::{PreflightProfile, Severity};
    let (mut doc, _) = render(&tagged_options());
    doc.metadata.info.document_title = "Tagged HTML".to_string();
    doc.structure.pdf_ua = true;
    let report = doc.preflight(PreflightProfile::PdfUa1);
    let errors: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.severity == Severity::Error || f.rule.starts_with("ua-"))
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
}
