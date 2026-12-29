//! Indirect objects and chains of references are ordinary PDF: `/Resources 5 0 R`, `/MediaBox
//! 7 0 R`, `/DescendantFonts 8 0 R`, an array entry that is itself a reference, and so on. The
//! parser must read them exactly like their inline forms, in the page tree, resources, fonts,
//! graphics states, image streams, annotations and document info.
//!
//! The test PDF is built with lopdf; every object mentioned below is deliberately an indirect
//! reference, most of them a chain of two references.

use lopdf::{dictionary, Document, Object, Stream, StringFormat};
use printpdf::*;

const MOCK_TTF: &[u8] = include_bytes!("assets/fonts/mock/mock_ttf.ttf");

const TO_UNICODE: &[u8] = b"\
    /CIDInit /ProcSet findresource begin\n\
    12 dict begin\n\
    begincmap\n\
    /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
    /CMapName /Adobe-Identity-UCS def\n\
    /CMapType 2 def\n\
    1 begincodespacerange\n\
    <0000> <FFFF>\n\
    endcodespacerange\n\
    2 beginbfchar\n\
    <0002> <0041>\n\
    <0003> <0042>\n\
    endbfchar\n\
    endcmap\n\
    CMapName currentdict /CMap defineresource pop\n\
    end\n\
    end\n";

/// Stores `object` and wraps it in two indirect references: `a 0 obj b 0 R endobj`,
/// `b 0 obj <object> endobj`, returned as `Object::Reference(a)`.
fn chained(doc: &mut Document, object: Object) -> Object {
    let target = doc.add_object(object);
    let alias = doc.add_object(Object::Reference(target));
    Object::Reference(alias)
}

fn pdf_with_indirect_objects() -> Vec<u8> {
    let mut doc = Document::with_version("1.4");
    let pages_id = doc.new_object_id();

    // /Info: every value is a reference to a reference to the string/name.
    let title = chained(&mut doc, Object::String(b"Indirect title".to_vec(), StringFormat::Literal));
    let author = chained(&mut doc, Object::String(b"Indirect author".to_vec(), StringFormat::Literal));
    let trapped = chained(&mut doc, Object::Name(b"True".to_vec()));
    let info_id = doc.add_object(dictionary! {
        "Title" => title,
        "Author" => author,
        "Trapped" => trapped,
    });
    let info_alias = doc.add_object(Object::Reference(info_id));
    doc.trailer.set("Info", Object::Reference(info_alias));

    // Type0 font: the font dictionary, its /DescendantFonts (an indirect array), the descendant
    // dictionary, /FontDescriptor, /FontFile2, /ToUnicode and /Encoding all go through reference
    // chains.
    let font_file = chained(&mut doc, Object::Stream(Stream::new(dictionary! {}, MOCK_TTF.to_vec())));
    let descriptor_id = doc.add_object(dictionary! {
        "Type" => "FontDescriptor",
        "FontName" => "ABCDEF+MockTT",
        "Flags" => 4,
        "FontBBox" => vec![0.into(), (-200).into(), 1000.into(), 800.into()],
        "ItalicAngle" => 0,
        "Ascent" => 800,
        "Descent" => -200,
        "CapHeight" => 700,
        "StemV" => 80,
        "FontFile2" => font_file,
    });
    let descriptor_alias = doc.add_object(Object::Reference(descriptor_id));
    let descendant_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "CIDFontType2",
        "BaseFont" => "ABCDEF+MockTT",
        "CIDSystemInfo" => dictionary! {
            "Registry" => Object::String(b"Adobe".to_vec(), StringFormat::Literal),
            "Ordering" => Object::String(b"Identity".to_vec(), StringFormat::Literal),
            "Supplement" => 0,
        },
        "FontDescriptor" => Object::Reference(descriptor_alias),
        "CIDToGIDMap" => "Identity",
    });
    let descendant_array_id = doc.add_object(Object::Array(vec![Object::Reference(descendant_id)]));
    let descendant_array_alias = doc.add_object(Object::Reference(descendant_array_id));
    let descendant_array_alias2 = doc.add_object(Object::Reference(descendant_array_alias));
    let encoding_name = chained(&mut doc, Object::Name(b"Identity-H".to_vec()));
    let to_unicode = chained(&mut doc, Object::Stream(Stream::new(dictionary! {}, TO_UNICODE.to_vec())));
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type0",
        "BaseFont" => "ABCDEF+MockTT",
        "Encoding" => encoding_name,
        "DescendantFonts" => Object::Reference(descendant_array_alias2),
        "ToUnicode" => to_unicode,
    });
    let font_alias = doc.add_object(Object::Reference(font_id));

    // ExtGState with indirect values and an indirect category dictionary.
    let dash_4 = chained(&mut doc, Object::Integer(4));
    let dash_2 = chained(&mut doc, Object::Integer(2));
    let dash = chained(&mut doc, Object::Array(vec![dash_4, dash_2]));
    let lw = chained(&mut doc, Object::Real(3.0));
    let ca = chained(&mut doc, Object::Real(0.25));
    let ri = chained(&mut doc, Object::Name(b"Perceptual".to_vec()));
    let gs_id = doc.add_object(dictionary! {
        "Type" => "ExtGState",
        "LW" => lw,
        "CA" => ca,
        "RI" => ri,
        "D" => dash,
    });
    let gs_alias = doc.add_object(Object::Reference(gs_id));
    let gs_category_id = doc.add_object(dictionary! { "GS1" => Object::Reference(gs_alias) });
    let gs_category_alias = doc.add_object(Object::Reference(gs_category_id));

    // Image XObject with indirect dimensions, color space, mask and stream reference.
    let smask_width = chained(&mut doc, Object::Integer(1));
    let smask_height = chained(&mut doc, Object::Integer(1));
    let smask_bpc = chained(&mut doc, Object::Integer(8));
    let smask_cs = chained(&mut doc, Object::Name(b"DeviceGray".to_vec()));
    let smask_id = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => smask_width,
            "Height" => smask_height,
            "BitsPerComponent" => smask_bpc,
            "ColorSpace" => smask_cs,
        },
        vec![128],
    ));
    let smask_alias = doc.add_object(Object::Reference(smask_id));
    let smask_alias = doc.add_object(Object::Reference(smask_alias));
    let image_width = chained(&mut doc, Object::Integer(1));
    let image_height = chained(&mut doc, Object::Integer(1));
    let image_bpc = chained(&mut doc, Object::Integer(8));
    let image_cs = chained(&mut doc, Object::Name(b"DeviceRGB".to_vec()));
    let image_id = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => image_width,
            "Height" => image_height,
            "BitsPerComponent" => image_bpc,
            "ColorSpace" => image_cs,
            "SMask" => Object::Reference(smask_alias),
        },
        vec![255, 0, 0],
    ));
    let image_alias = doc.add_object(Object::Reference(image_id));
    let image_alias = doc.add_object(Object::Reference(image_alias));
    let xobject_category_id = doc.add_object(dictionary! { "Im1" => Object::Reference(image_alias) });
    let xobject_category_alias = doc.add_object(Object::Reference(xobject_category_id));

    // /Resources is an indirect reference chain, as are its categories.
    let resources_id = doc.add_object(dictionary! {
        "Font" => dictionary! { "C2_0" => Object::Reference(font_alias) },
        "ExtGState" => Object::Reference(gs_category_alias),
        "XObject" => Object::Reference(xobject_category_alias),
    });
    let resources_alias = doc.add_object(Object::Reference(resources_id));
    let resources_alias = doc.add_object(Object::Reference(resources_alias));

    // Page content: /Contents is a reference chain to an array of stream references.
    let s1 = doc.add_object(Stream::new(
        dictionary! {},
        b"/GS1 gs\nq 1 0 0 1 0 0 cm /Im1 Do Q".to_vec(),
    ));
    let s2 = doc.add_object(Stream::new(
        dictionary! {},
        b"BT /C2_0 24 Tf 72 700 Td <00020003> Tj ET".to_vec(),
    ));
    let contents_array = doc.add_object(Object::Array(vec![
        Object::Reference(s1),
        Object::Reference(s2),
    ]));
    let contents_alias = doc.add_object(Object::Reference(contents_array));

    // Link annotation with indirect /Annots, /Rect, /A, /Border, /C, /H and /Contents.
    let rect = chained(
        &mut doc,
        Object::Array(vec![
            Object::Integer(10),
            Object::Integer(20),
            Object::Integer(110),
            Object::Integer(70),
        ]),
    );
    let action_s = chained(&mut doc, Object::Name(b"URI".to_vec()));
    let action_uri = chained(
        &mut doc,
        Object::String(b"https://example.com".to_vec(), StringFormat::Literal),
    );
    let action_id = doc.add_object(dictionary! {
        "Type" => "Action",
        "S" => action_s,
        "URI" => action_uri,
    });
    let action_alias = doc.add_object(Object::Reference(action_id));
    let annot_subtype = chained(&mut doc, Object::Name(b"Link".to_vec()));
    let border = chained(
        &mut doc,
        Object::Array(vec![Object::Integer(1), Object::Integer(2), Object::Integer(3)]),
    );
    let color_r = chained(&mut doc, Object::Real(1.0));
    let color_g = chained(&mut doc, Object::Real(0.0));
    let color_b = chained(&mut doc, Object::Real(0.0));
    let color = chained(&mut doc, Object::Array(vec![color_r, color_g, color_b]));
    let highlight = chained(&mut doc, Object::Name(b"O".to_vec()));
    let contents = chained(
        &mut doc,
        Object::String(b"Indirect link".to_vec(), StringFormat::Literal),
    );
    let annot_id = doc.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => annot_subtype,
        "Rect" => rect,
        "A" => Object::Reference(action_alias),
        "Border" => border,
        "C" => color,
        "H" => highlight,
        "Contents" => contents,
    });
    let annot_alias = doc.add_object(Object::Reference(annot_id));
    let annots_array = doc.add_object(Object::Array(vec![Object::Reference(annot_alias)]));
    let annots_alias = doc.add_object(Object::Reference(annots_array));

    // The page inherits /MediaBox and /Resources from the Pages node, through an indirect
    // /Parent chain.
    let pages_alias = doc.add_object(Object::Reference(pages_id));
    let crop = chained(
        &mut doc,
        Object::Array(vec![0.into(), 0.into(), 400.into(), 600.into()]),
    );
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => Object::Reference(pages_alias),
        "CropBox" => crop,
        "Contents" => Object::Reference(contents_alias),
        "Annots" => Object::Reference(annots_alias),
    });
    let media = chained(
        &mut doc,
        Object::Array(vec![0.into(), 0.into(), 595.into(), 842.into()]),
    );
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Count" => 1,
            "Kids" => vec![Object::Reference(page_id)],
            "MediaBox" => media,
            "Resources" => Object::Reference(resources_alias),
        }),
    );
    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => Object::Reference(pages_id),
    });
    doc.trailer.set("Root", Object::Reference(catalog));
    let mut out = Vec::new();
    doc.save_to(&mut out).expect("lopdf save");
    out
}

#[test]
fn indirect_objects_are_read_like_inline_ones() {
    let bytes = pdf_with_indirect_objects();
    let mut warnings = Vec::new();
    let doc = PdfDocument::parse(&bytes, &PdfParseOptions::default(), &mut warnings)
        .expect("parse hand-built PDF");
    let messages: Vec<String> = warnings.iter().map(|w| w.msg.clone()).collect();
    eprintln!("warnings: {messages:#?}");

    // /Info through a reference chain.
    assert_eq!(doc.metadata.info.document_title, "Indirect title");
    assert_eq!(doc.metadata.info.author, "Indirect author");
    assert!(doc.metadata.info.trapped);

    // Inherited /MediaBox on the Pages node via indirect /Parent; indirect /CropBox on the page.
    let page = &doc.pages[0];
    assert!((page.media_box.width.0 - 595.0).abs() < 0.01, "{:?}", page.media_box);
    assert!((page.media_box.height.0 - 842.0).abs() < 0.01, "{:?}", page.media_box);
    assert!((page.crop_box.width.0 - 400.0).abs() < 0.01, "{:?}", page.crop_box);
    assert!((page.crop_box.height.0 - 600.0).abs() < 0.01, "{:?}", page.crop_box);

    // /Contents as an indirect chain to an array of stream references; the Type0 font itself
    // goes through reference chains for its dictionary, DescendantFonts array and ToUnicode.
    let text: String = doc.extract_text().iter().flatten().flat_map(|s| s.chars()).collect();
    assert!(text.contains("AB"), "text was not decoded: {text:?}");
    assert!(doc.resources.fonts.map.contains_key(&FontId("C2_0".to_string())));

    // ExtGState values were indirect.
    let gs = doc
        .resources
        .extgstates
        .map
        .get(&ExtendedGraphicsStateId("GS1".to_string()))
        .expect("GS1 graphics state");
    assert_eq!(gs.line_width(), 3.0);
    assert_eq!(gs.current_stroke_alpha(), 0.25);
    assert_eq!(gs.rendering_intent(), RenderingIntent::Perceptual);
    let dash = gs.line_dash_pattern().as_ref().expect("dash pattern");
    assert_eq!(dash.pattern.as_slice(), &[4.0, 2.0]);
    assert!(page
        .ops
        .iter()
        .any(|op| matches!(op, Op::LoadGraphicsState { gs } if gs.0 == "GS1")));

    // XObject category and image stream through reference chains.
    assert!(doc.resources.xobjects.map.contains_key(&XObjectId("Im1".to_string())));
    if cfg!(feature = "images") {
        match doc.resources.xobjects.map.get(&XObjectId("Im1".to_string())) {
            Some(XObject::Image(image)) => assert_eq!((image.width, image.height), (1, 1)),
            other => panic!("expected an image, got {other:?}"),
        }
    }

    // Link annotation with every entry indirect.
    let links: Vec<&LinkAnnotation> = page
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::LinkAnnotation { link } => Some(link),
            _ => None,
        })
        .collect();
    assert_eq!(links.len(), 1, "link annotation not read: {:?}", page.ops);
    let link = links[0];
    assert_eq!(link.actions, Actions::Uri("https://example.com".to_string()));
    assert!((link.rect.width.0 - 100.0).abs() < 0.01);
    assert!((link.rect.height.0 - 50.0).abs() < 0.01);
    assert_eq!(link.border, BorderArray::Solid([1.0, 2.0, 3.0]));
    assert_eq!(link.color, ColorArray::Rgb([1.0, 0.0, 0.0]));
    assert_eq!(link.highlighting, HighlightingMode::Outline);
    assert_eq!(link.contents.as_deref(), Some("Indirect link"));

    for message in &messages {
        assert!(
            !message.contains("Invalid dictionary reference")
                && !message.contains("Invalid stream reference")
                && !message.contains("missing DescendantFonts")
                && !message.contains("Cannot resolve"),
            "unexpected warning for an indirect object: {message}"
        );
    }

    // The same PDF still has all of this after a parse -> save -> parse round trip.
    let saved = doc.save(&PdfSaveOptions::default(), &mut Vec::new());
    let mut again_warnings = Vec::new();
    let again = PdfDocument::parse(&saved, &PdfParseOptions::default(), &mut again_warnings)
        .expect("parse saved PDF");
    let again_text: String = again
        .extract_text()
        .iter()
        .flatten()
        .flat_map(|s| s.chars())
        .collect();
    assert!(again_text.contains("AB"), "{again_text:?}");
    assert!(again.resources.xobjects.map.contains_key(&XObjectId("Im1".to_string())));
}
