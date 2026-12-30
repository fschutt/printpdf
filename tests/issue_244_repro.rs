//! Regression test for <https://github.com/fschutt/printpdf/issues/244>.
//!
//! The issue had two independent symptoms:
//!
//! 1. Parsing and re-saving a PDF with a CMYK background rectangle (`0 0 0 0 k ... re f`)
//!    turned the whole page black because `printpdf` ignored the `k` / `K` operators.
//! 2. Embedded simple Type1C (bare CFF) fonts did not survive parse + save: the text
//!    disappeared because the bare CFF font had no cmap that could map characters to glyphs.
//!
//! The input PDFs are built directly with `lopdf` so the test is independent of
//! printpdf's own serializer. The CFF program is the CFF table of the repository's mock
//! name-keyed OpenType-CFF font (`tests/assets/fonts/mock/mock_cff_named.otf`), embedded as
//! `/FontFile3 /Subtype /Type1C`, the same way Quartz/Distiller embed simple Type1C fonts.
//!
//! The tests use only APIs that have been stable since 0.8.x so the same file can be run on
//! old commits to show the failures and on master to show the fixes.

use std::io::Write;
use std::process::{Command, Stdio};

use lopdf::{dictionary, Document, Object, Stream};
use printpdf::{PdfDocument, PdfParseOptions, PdfSaveOptions};

#[cfg(feature = "text_layout")]
const MOCK_OTF: &[u8] = include_bytes!("assets/fonts/mock/mock_cff_named.otf");
const MOCK_TTF: &[u8] = include_bytes!("assets/fonts/mock/mock_ttf.ttf");

/// The `CFF ` table of an OpenType font.
#[cfg(feature = "text_layout")]
fn cff_table(otf: &[u8]) -> Vec<u8> {
    let count = usize::from(u16::from_be_bytes([otf[4], otf[5]]));
    for i in 0..count {
        let rec = &otf[12 + 16 * i..28 + 16 * i];
        if &rec[..4] == b"CFF " {
            let off = u32::from_be_bytes([rec[8], rec[9], rec[10], rec[11]]) as usize;
            let len = u32::from_be_bytes([rec[12], rec[13], rec[14], rec[15]]) as usize;
            return otf[off..off + len].to_vec();
        }
    }
    panic!("mock font has no CFF table");
}

fn save_lopdf(mut doc: Document) -> Vec<u8> {
    let mut out = Vec::new();
    doc.save_to(&mut out).expect("lopdf save");
    out
}

/// A one-page PDF with a CMYK white background rectangle, CMYK black text and a CMYK stroke.
fn pdf_with_cmyk_background() -> Vec<u8> {
    let mut doc = Document::with_version("1.4");
    let pages_id = doc.new_object_id();
    let content = b"\
        0 0 0 0 k\n\
        0 0 595 842 re\n\
        f\n\
        0 0 0 1 k\n\
        BT /F1 36 Tf 72 700 Td (TEST) Tj ET\n\
        1 0 0 0 K\n\
        2 w\n\
        72 120 200 80 re\n\
        S\n";
    let content_id = doc.add_object(Stream::new(dictionary! {}, content.to_vec()));
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
        "Encoding" => "WinAnsiEncoding",
    });
    let page = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => Object::Reference(pages_id),
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => Object::Reference(font_id) } },
        "Contents" => Object::Reference(content_id),
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Count" => 1,
            "Kids" => vec![Object::Reference(page)],
        }),
    );
    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => Object::Reference(pages_id),
    });
    doc.trailer.set("Root", Object::Reference(catalog));
    save_lopdf(doc)
}

/// A one-page PDF whose only content is `ABCDE` in a simple Type1C font (`/FontFile3 /Type1C`).
#[cfg(feature = "text_layout")]
fn pdf_with_type1c_font() -> Vec<u8> {
    // Codes 0x41..=0x45 map to U+0041..=U+0045, as the reporter's analyzer reported
    // "unicode: yes" for the embedded Type1C fonts.
    const TO_UNICODE: &[u8] = b"\
        /CIDInit /ProcSet findresource begin\n\
        12 dict begin\n\
        begincmap\n\
        /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
        /CMapName /Adobe-Identity-UCS def\n\
        /CMapType 2 def\n\
        1 begincodespacerange\n\
        <00> <FF>\n\
        endcodespacerange\n\
        1 beginbfrange\n\
        <41> <45> <0041>\n\
        endbfrange\n\
        endcmap\n\
        CMapName currentdict /CMap defineresource pop\n\
        end\n\
        end\n";

    let mut doc = Document::with_version("1.4");
    let pages_id = doc.new_object_id();

    let program = doc.add_object(Stream::new(
        dictionary! { "Subtype" => "Type1C" },
        cff_table(MOCK_OTF),
    ));
    let descriptor = doc.add_object(dictionary! {
        "Type" => "FontDescriptor",
        "FontName" => "ABCDEF+MockFont",
        "Flags" => 32,
        "FontBBox" => vec![0.into(), 0.into(), 1000.into(), 1000.into()],
        "ItalicAngle" => 0,
        "Ascent" => 800,
        "Descent" => -200,
        "CapHeight" => 700,
        "StemV" => 80,
        "FontFile3" => Object::Reference(program),
    });
    let to_unicode = doc.add_object(Stream::new(dictionary! {}, TO_UNICODE.to_vec()));
    let font = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "ABCDEF+MockFont",
        "FirstChar" => 32,
        "LastChar" => 255,
        "Widths" => vec![Object::Integer(500); 224],
        "Encoding" => "WinAnsiEncoding",
        "FontDescriptor" => Object::Reference(descriptor),
        "ToUnicode" => Object::Reference(to_unicode),
    });

    let content_id = doc.add_object(Stream::new(
        dictionary! {},
        b"BT /F1 36 Tf 72 700 Td (ABCDE) Tj ET".to_vec(),
    ));
    let page = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => Object::Reference(pages_id),
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => Object::Reference(font) } },
        "Contents" => Object::Reference(content_id),
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Count" => 1,
            "Kids" => vec![Object::Reference(page)],
        }),
    );
    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => Object::Reference(pages_id),
    });
    doc.trailer.set("Root", Object::Reference(catalog));
    save_lopdf(doc)
}

/// A one-page PDF whose Type0 font `/C2_0` stores `/DescendantFonts` as an indirect reference
/// to the array (the valid PDF form that produced issue #244's
/// `Type0 font C2_0 missing DescendantFonts` warning in 0.8.2). The font shows `AB` as CIDs
/// 2 and 3 of the mock TrueType font, with a ToUnicode CMap.
fn pdf_with_indirect_descendant_fonts() -> Vec<u8> {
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

    let mut doc = Document::with_version("1.4");
    let pages_id = doc.new_object_id();

    let program = doc.add_object(Stream::new(dictionary! {}, MOCK_TTF.to_vec()));
    let descriptor = doc.add_object(dictionary! {
        "Type" => "FontDescriptor",
        "FontName" => "ABCDEF+MockTT",
        "Flags" => 4,
        "FontBBox" => vec![0.into(), (-200).into(), 1000.into(), 800.into()],
        "ItalicAngle" => 0,
        "Ascent" => 800,
        "Descent" => -200,
        "CapHeight" => 700,
        "StemV" => 80,
        "FontFile2" => Object::Reference(program),
    });
    let descendant = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "CIDFontType2",
        "BaseFont" => "ABCDEF+MockTT",
        "CIDSystemInfo" => dictionary! {
            "Registry" => Object::String(b"Adobe".to_vec(), lopdf::StringFormat::Literal),
            "Ordering" => Object::String(b"Identity".to_vec(), lopdf::StringFormat::Literal),
            "Supplement" => 0,
        },
        "FontDescriptor" => Object::Reference(descriptor),
        "CIDToGIDMap" => "Identity",
    });
    let descendant_array = doc.add_object(Object::Array(vec![Object::Reference(descendant)]));
    let to_unicode = doc.add_object(Stream::new(dictionary! {}, TO_UNICODE.to_vec()));
    let font = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type0",
        "BaseFont" => "ABCDEF+MockTT",
        "Encoding" => "Identity-H",
        "DescendantFonts" => Object::Reference(descendant_array),
        "ToUnicode" => Object::Reference(to_unicode),
    });

    let content_id = doc.add_object(Stream::new(
        dictionary! {},
        b"BT /C2_0 36 Tf 72 700 Td <00020003> Tj ET".to_vec(),
    ));
    let page = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => Object::Reference(pages_id),
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "C2_0" => Object::Reference(font) } },
        "Contents" => Object::Reference(content_id),
    });
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Count" => 1,
            "Kids" => vec![Object::Reference(page)],
        }),
    );
    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => Object::Reference(pages_id),
    });
    doc.trailer.set("Root", Object::Reference(catalog));
    save_lopdf(doc)
}

fn parse(bytes: &[u8]) -> (PdfDocument, Vec<String>) {
    let mut warnings = Vec::new();
    let doc = PdfDocument::parse(bytes, &PdfParseOptions::default(), &mut warnings)
        .expect("printpdf parse");
    let messages = warnings.into_iter().map(|w| w.msg).collect();
    (doc, messages)
}

fn resave(bytes: &[u8]) -> (Vec<u8>, Vec<String>, PdfDocument) {
    let (doc, _) = parse(bytes);
    let mut save_warnings = Vec::new();
    let saved = doc.save(&PdfSaveOptions::default(), &mut save_warnings);
    let messages = save_warnings.into_iter().map(|w| w.msg).collect();
    (saved, messages, doc)
}

struct Rendered {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
}

impl Rendered {
    /// (near-white pixels, dark pixels)
    fn counts(&self) -> (usize, usize) {
        let mut white = 0;
        let mut dark = 0;
        for px in self.rgb.chunks_exact(3) {
            if px[0] > 245 && px[1] > 245 && px[2] > 245 {
                white += 1;
            }
            if px[0] < 80 && px[1] < 80 && px[2] < 80 {
                dark += 1;
            }
        }
        (white, dark)
    }

    fn top_left(&self) -> [u8; 3] {
        [self.rgb[0], self.rgb[1], self.rgb[2]]
    }

    fn white_fraction(&self) -> f64 {
        self.counts().0 as f64 / (self.width * self.height) as f64
    }
}

fn parse_ppm(data: &[u8]) -> Rendered {
    assert!(data.starts_with(b"P6"), "expected binary PPM from pdftoppm");
    let mut fields = Vec::new();
    let mut pos = 2;
    while fields.len() < 3 {
        while pos < data.len() && (data[pos].is_ascii_whitespace() || data[pos] == b'#') {
            if data[pos] == b'#' {
                while pos < data.len() && data[pos] != b'\n' {
                    pos += 1;
                }
            } else {
                pos += 1;
            }
        }
        let start = pos;
        while pos < data.len() && data[pos].is_ascii_digit() {
            pos += 1;
        }
        fields.push(
            std::str::from_utf8(&data[start..pos])
                .unwrap()
                .parse::<usize>()
                .expect("ppm header field"),
        );
    }
    pos += 1; // single whitespace byte after maxval
    let (width, height) = (fields[0], fields[1]);
    let rgb = data[pos..pos + width * height * 3].to_vec();
    Rendered { width, height, rgb }
}

/// Whether `tool` is a real poppler binary. The Windows CI runner has a different
/// `pdftotext` on its PATH, whose output is empty; require the poppler version banner.
fn poppler_tool_ready(tool: &str) -> bool {
    Command::new(tool)
        .arg("-v")
        .output()
        .map(|out| {
            let banner = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            banner.to_lowercase().contains("poppler")
        })
        .unwrap_or(false)
}

fn render_with_pdftoppm(pdf: &[u8]) -> Option<Rendered> {
    if !poppler_tool_ready("pdftoppm") {
        eprintln!("skipping render assertion: pdftoppm (poppler) not installed");
        return None;
    }
    let mut child = Command::new("pdftoppm")
        .args(["-r", "72", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    child.stdin.take().unwrap().write_all(pdf).unwrap();
    let out = child.wait_with_output().expect("pdftoppm runs");
    Some(parse_ppm(&out.stdout))
}

fn text_with_pdftotext(pdf: &[u8]) -> Option<String> {
    if !poppler_tool_ready("pdftotext") {
        eprintln!("skipping text assertion: pdftotext (poppler) not installed");
        return None;
    }
    let mut child = Command::new("pdftotext")
        .args(["-", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    child.stdin.take().unwrap().write_all(pdf).unwrap();
    let out = child.wait_with_output().expect("pdftotext runs");
    Some(String::from_utf8_lossy(&out.stdout).to_string())
}

#[test]
fn issue_244_cmyk_background_is_not_black_after_parse_and_save() {
    let input = pdf_with_cmyk_background();
    let (saved, save_warnings, doc) = resave(&input);
    let (_, parse_warnings) = parse(&input);
    let ops_debug = format!("{:?}", doc.pages[0].ops);
    let all_warnings: Vec<&String> = parse_warnings.iter().chain(save_warnings.iter()).collect();
    eprintln!("warnings: {all_warnings:#?}");
    eprintln!("parsed ops contain CMYK: {}", ops_debug.contains("Cmyk"));

    if let Some(rendered) = render_with_pdftoppm(&input) {
        let input_white = rendered.white_fraction();
        eprintln!(
            "input: white={:.4} corner={:?} counts={:?}",
            input_white,
            rendered.top_left(),
            rendered.counts()
        );
        assert!(input_white > 0.8, "input fixture should be mostly white");
    }

    if let Some(rendered) = render_with_pdftoppm(&saved) {
        let (white, dark) = rendered.counts();
        eprintln!(
            "saved: white={:.4} corner={:?} counts=({white}, {dark})",
            rendered.white_fraction(),
            rendered.top_left()
        );
        let corner = rendered.top_left();
        assert!(
            corner.iter().all(|&c| c > 245),
            "top-left background pixel should be white, got {corner:?} — CMYK background turned black"
        );
        assert!(
            rendered.white_fraction() > 0.8,
            "saved page should be mostly white, got white fraction {:.4}",
            rendered.white_fraction()
        );
        assert!(
            dark > 100,
            "saved page should contain black text ink, found only {dark} dark pixels"
        );
    }

    for msg in parse_warnings.iter().chain(save_warnings.iter()) {
        assert!(
            !msg.contains("unhandled operator 'k'") && !msg.contains("unhandled operator 'K'"),
            "CMYK operators were dropped: {msg}"
        );
    }
    assert!(
        ops_debug.contains("Cmyk"),
        "parsed ops contain no CMYK color:\n{ops_debug}"
    );
}

#[test]
#[cfg(feature = "text_layout")]
fn issue_244_type1c_font_and_text_survive_parse_and_save() {
    let input = pdf_with_type1c_font();

    if let Some(text) = text_with_pdftotext(&input) {
        eprintln!("input pdftotext: {text:?}");
        assert!(text.contains("ABCDE"), "input fixture must contain its Type1C text");
    }

    let (saved, save_warnings, doc) = resave(&input);
    let (reparsed, parse_warnings) = parse(&saved);

    for msg in parse_warnings.iter().chain(save_warnings.iter()) {
        assert!(
            !msg.contains("Failed to parse font data")
                && !msg.contains("Unknown base font")
                && !msg.contains("Failed to create allsorts Font"),
            "embedded Type1C font failed to parse: {msg}"
        );
    }
    eprintln!(
        "fonts after parse: {}, after reparse: {}",
        doc.resources.fonts.map.len(),
        reparsed.resources.fonts.map.len()
    );

    if let Some(text) = text_with_pdftotext(&saved) {
        eprintln!("saved pdftotext: {text:?}");
        assert!(
            text.contains("ABCDE"),
            "text was lost after parse+save; pdftotext returned {text:?}"
        );
    }

    assert_eq!(doc.resources.fonts.map.len(), 1, "parsed font was not kept");
    assert_eq!(
        reparsed.resources.fonts.map.len(),
        1,
        "the saved PDF lost the embedded Type1C font"
    );

    if let Some(rendered) = render_with_pdftoppm(&saved) {
        let (white, dark) = rendered.counts();
        eprintln!(
            "saved: white={:.4} dark={dark}",
            rendered.white_fraction()
        );
        assert!(
            dark > 100,
            "saved page has no visible Type1C text ink (only {dark} dark pixels; white={white})"
        );
    }
}

#[test]
fn issue_244_type0_font_with_indirect_descendant_array_parses() {
    let input = pdf_with_indirect_descendant_fonts();

    if let Some(text) = text_with_pdftotext(&input) {
        eprintln!("input pdftotext: {text:?}");
        assert!(text.contains("AB"), "input fixture must contain its Type0 text");
    }

    let (doc, parse_warnings) = parse(&input);
    let mut save_warnings = Vec::new();
    let saved = doc.save(&PdfSaveOptions::default(), &mut save_warnings);
    let save_warnings: Vec<String> = save_warnings.into_iter().map(|w| w.msg).collect();
    let (reparsed, reparse_warnings) = parse(&saved);

    eprintln!("parse warnings: {parse_warnings:?}");
    eprintln!("save warnings: {save_warnings:?}");
    eprintln!("reparse warnings: {reparse_warnings:?}");
    eprintln!(
        "fonts after parse: {}, after reparse: {}",
        doc.resources.fonts.map.len(),
        reparsed.resources.fonts.map.len()
    );

    for msg in parse_warnings
        .iter()
        .chain(save_warnings.iter())
        .chain(reparse_warnings.iter())
    {
        assert!(
            !msg.contains("missing DescendantFonts")
                && !msg.contains("Cannot resolve descendant font")
                && !msg.contains("has no parsable font program"),
            "indirect DescendantFonts array was not resolved: {msg}"
        );
    }
    assert_eq!(doc.resources.fonts.map.len(), 1, "parsed Type0 font was not kept");
    assert_eq!(
        reparsed.resources.fonts.map.len(),
        1,
        "the saved PDF lost the Type0 font"
    );

    if let Some(text) = text_with_pdftotext(&saved) {
        eprintln!("saved pdftotext: {text:?}");
        assert!(
            text.contains("AB"),
            "text of the Type0 font was lost after parse+save; pdftotext returned {text:?}"
        );
    }

    if let Some(rendered) = render_with_pdftoppm(&saved) {
        let (white, dark) = rendered.counts();
        eprintln!("saved: white={:.4} dark={dark}", rendered.white_fraction());
        assert!(
            dark > 100,
            "saved page has no visible Type0 text ink (only {dark} dark pixels; white={white})"
        );
    }
}
