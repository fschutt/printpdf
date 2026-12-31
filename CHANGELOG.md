# Changelog

All notable changes to printpdf are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## Unreleased

### Added

- JPEG files are embedded in the PDF without re-encoding them, so they do not lose quality. Their metadata (EXIF, XMP, comments, thumbnails and color profiles) is removed. CMYK files, damaged files, files with more than 8 bits per sample and unusual JPEG variants (neither baseline nor progressive) are still re-encoded (#334).
- `RawImage::jpeg` (type `JpegSource`): the JPEG file that an image was decoded from. It is ignored if the image was modified after decoding (#334).
- `RawImage::interpolate`: asks the PDF viewer to smooth an image that is drawn larger than its pixels (`/Interpolate`), like `ImageXObject::interpolate` in 0.7. The default is `false`, as it has been since 0.8 (#336).
- `StructRole::ALL` lists every standard structure type, `Color::to_rgb` returns the RGB components of a color, and `Time` and `Offset` implement `FromStr`.
- `units::A4_WIDTH_MM` and `units::A4_HEIGHT_MM`, the default page size in millimeters.
- Namespace constants `xmp::PDFA_XMP_NAMESPACE` and `xmp::DC_XMP_NAMESPACE`.

### Changed

- **Breaking:** `RawImage` has a new public field `jpeg`. Set it to `None` if you create a `RawImage` yourself. JSON without this field can still be read (#334).
- **Breaking:** `RawImage` has a new public field `interpolate`. Set it to `false` if you create a `RawImage` yourself. JSON without this field can still be read (#336).
- **Breaking:** `RawImage::decode_from_bytes` applies the EXIF orientation: `pixels`, `width` and `height` are now those of the upright image (#334).
- **Breaking:** In `ImageOptimizationOptions::default()`, `quality` and `max_image_size` are now `None` (before: `Some(0.85)` and `Some("2MB")`). Large images are therefore no longer scaled down by default. If you set `quality`, JPEG files are re-encoded with it. Images in other formats are still encoded with quality 0.85 by default (#334).
- With `image_optimization: None`, JPEG files are embedded without re-encoding them, instead of as uncompressed pixels (#334).
- The minimum version of the `image` crate is now 0.25.4 (#334).
- PDF/A `a` variants now write `pdfaid:conformance` as `A` when the document has structure elements; without structure elements they still claim `B` and save warns. Level `u` still claims `B`.
- On WebAssembly targets, saved PDF and XMP metadata dates are the configured `DateTime` instead of always 1970-01-01.
- `shape::layout_to_ops` and `layout_to_ops_with_offset` now emit `/ActualText` spans, draw inline run backgrounds, and mark fully transparent text invisible. `render_unified_layout_public` draws run backgrounds, and HTML text uses synthetic bold when the font has no bold cut.
- `xml_to_pdf_pages_debug` no longer prints progress and debug dumps to stderr; they are returned in `PdfDebugInfo`.

### Fixed

- Photos with an EXIF orientation are now displayed upright in the PDF. Before, photos taken with a rotated camera appeared sideways or upside down (#334).
- Parsing a PDF and saving it again no longer re-encodes its JPEG images, except for images with a soft mask (#334).
- `PdfPage::to_svg` draws images with the same position, size and rotation as the PDF (#334).
- Parsing a PDF and saving it again, and `optimize_images`, keep `/Interpolate true` of an image. Before, it was written as `false` (#336).
- PDF/A files no longer contain images with `/Interpolate true`, which PDF/A does not allow. It is written as `false`, with a warning. Before, images of a parsed PDF that are kept as they are could have it (#336).
- Images in `BGR8`, `BGRA8`, `RGBA16` and float formats are encoded with the right channel order and with their alpha channel in the combined `/SMask`, and float samples are clamped and scaled instead of written as raw bytes. Before, these formats could come out with swapped colors or without their alpha.
- Soft masks with LZW or RunLength compression now compress the alpha samples instead of the color samples.
- ICC output intents write `/Range` with one `0 1` pair per component instead of always four pairs.
- Base64 data URLs are decoded consistently for fonts and `<img>` sources in `from_html`.

## 0.14.0 - 2026-12-19

### Added

- Tagged PDF and PDF/UA-1: `PdfDocument::structure` and the ops `BeginStructElement`, `EndStructElement`, `BeginArtifact`, `EndArtifact`. `parse` does not read the structure tree back yet (#328).
- Tagged HTML: `GeneratePdfOptions::tagged` (`ppdf html --tagged`) (#330).
- Preflight profile PDF/UA-1: `PreflightProfile::PdfUa1` (`ppdf check --profile pdfua-1`) (#331).
- E-invoices (feature `invoice`): `PdfDocument::add_einvoice_attachment` for ZUGFeRD 2.x, Factur-X 1.0, XRechnung and Order-X 1.0 (#322, #323, #332).
- File attachments: `PdfDocument::attachments` (read and write) (#322).
- XMP extensions: `XmpMetadata::extensions`, with `XmpExtension::tdm_rep` for TDMRep (#322, #323).
- `LinkAnnotation::contents` (`/Contents`). `from_html` fills it from the link text (#330).

### Changed

- **Breaking:** `Op` has four new variants (see Added) (#328).
- **Breaking:** new struct fields `PdfDocument::attachments`, `PdfDocument::structure`, `XmpMetadata::extensions`, `GeneratePdfOptions::tagged` and `LinkAnnotation::contents` (#322, #328, #330).
- **Breaking:** `PreflightProfile` has the new variant `PdfUa1` (#331).
- Require rust-fontconfig 5.4 (#332).
- XMP metadata and SVG output escape every value (#324).
- The preflight reads XMP metadata as XML (#325).
- CI checks PDF/A, PDF/UA and e-invoice output with veraPDF, Mustang and the KoSIT validator (#322, #323, #328).

### Fixed

- PDF text strings without a byte order mark are read as PDFDocEncoding (#329).
- Text strings with control characters read back the same after saving (#329).
- Numbers beyond the range of `f32` in a parsed PDF are clamped, and NaN counts as no number (#326).
- `RawHtml::preprocess` no longer removes the wrong elements when tag names differ in case or attributes contain `>` (#325).

### Security

- `forms::fill_form` no longer copies unchecked operators from a field's `/DA` string into the PDF (#324).
- The ToUnicode CMap escapes the font id (#324).

## 0.13.4 - 2026-12-17

### Changed

- Update azul-css, azul-core and azul-layout to 0.0.24 (#319).
- `from_html` places a link over its text, one area per line. A link to an element without text is left out with a warning (#319).

## 0.13.3 - 2026-12-17

### Changed

- Update azul-css, azul-core and azul-layout to 0.0.23 (#318).

### Fixed

- `from_html` writes link annotations for `<a href>`. A link opens its URI, and `#id` goes to the page of that element (#318).

## 0.13.2 - 2026-12-14

### Changed

- printpdf is an `rlib` only. Building it no longer writes a `libprintpdf` shared library or a `printpdf.wasm` (#314).
- The browser package comes from the new crate `printpdf-wasm` (`wasm-pack build printpdf-wasm --target web --out-name printpdf`). The file names and the `Pdf_*` functions are unchanged (#314).
- The crates.io package does not contain `printpdf-wasm`. `docs/API.md` shows how to build the browser package from it (#314).

### Fixed

- `RawImage::optimize`, `apply_dithering`, `resize_to_fit_size` and `Svg::parse` return an error for huge images instead of exhausting memory (#292, #313).

## 0.13.1 - 2026-12-03

0.13.0 is yanked. It linked proprietary and GPL font files (#308, #309).

### Added

- `PdfDocument::replace_builtin_font` embeds your own font for text in a standard font. PDF/A and PDF/X require this (#309).
- The feature `include_base_fonts` (off by default) embeds the Foxit fonts of PDFium (BSD-3-Clause) for standard fonts in PDF/A and PDF/X documents (#309, #311).

### Changed

- **Breaking:** printpdf contains no font files for the 14 standard fonts, only their metrics (#308, #309).
- **Breaking:** PDF/A and PDF/X files embed standard fonts only with the feature `include_base_fonts` or `PdfDocument::replace_builtin_font`. The save warns otherwise (#309).
- **Breaking:** printpdf contains no CMYK profile. PDF/X files and CMYK-only PDF/A files need the new `PdfDocumentInfo::output_intent` (#312).
- The standard-font metrics come from the Foxit fonts of PDFium. The crate license is `MIT AND BSD-3-Clause` (#311).
- `BuiltinFont::get_parsed_font` returns a metrics-only face that measures text but cannot be embedded or drawn (#309, #311).
- HTML text in `Helvetica`, `Times`, `Courier`, `Symbol`, `ZapfDingbats` and their CSS names uses the standard fonts unembedded. A font of the same name in `XmlRenderOptions::fonts` still wins (#309, #311).
- `TextItem::GlyphIds` in a standard font are one-byte codes (#309).
- `optimize_text` also drops a redundant `/ActualText` on text in a Latin standard font (#309).

### Removed

- **Breaking:** `BuiltinFont::get_subset_font` and the `defaultfonts/` directory (#309).
- The proprietary and GPL font files in `examples/assets/fonts` (#309).
- The CMYK profile `src/res/CoatedFOGRA39.icc` (#312).

### Fixed

- The glyph names `onesuperior`, `twosuperior` and `threesuperior` decode in simple fonts (#309).
- `examples/assets/fonts/OFL.txt` and `Roboto-LICENSE.txt` name the right fonts (#309).
- Embedded fonts get a valid six-letter subset tag, and PDF/A-1 files get their `/CIDSet` (#309).

## 0.13.0 - 2026-11-25 [YANKED]

### Added

- `ppdf`, a command-line tool in its own crate: PDF to JSON and back, text, text box, SVG, font and image extraction, and HTML to PDF.
- `ppdf check` prints the preflight report.
- Preflight: `preflight_bytes`, `PdfDocument::preflight` and `PdfDocument::preflight_with_options` report structural problems and a subset of the PDF/A-1b, PDF/A-2b, PDF/X-1a and PDF/X-3 rules. It is not a certification (#211).
- Saving as PDF/A writes the XMP identification, an output intent, the header version, `/Print` flags on links and `/CIDSet` in PDF/A-1. PDF/X-1a files get an output intent.
- The 14 standard fonts are embedded when the conformance level requires it, except `Symbol` and `ZapfDingbats`.
- Saving warns about content the chosen standard forbids, such as transparency, layers, JavaScript or embedded files.
- `PdfConformance::is_pdfa`, `pdfa_part`, `pdfa_level`, `must_embed_fonts` and `is_transparency_allowed`.
- A saved PDF/A file is read back as its PDF/A variant.
- Patterns: `Pattern::Tiling` and `Pattern::Shading` as fill and stroke colors, with `PdfDocument::add_pattern`, `Op::SetFillPattern` and `Op::SetOutlinePattern`.
- Form XObjects read from a PDF are `XObject::Form` and are read by `extract_text`, `extract_text_boxes` and `to_svg`. `FormXObject::new` and `PdfDocument::add_form` create one in code.
- Variable fonts: `font_variation_axes`, `instantiate_variable_font_bytes` and `PdfDocument::add_variable_font` (#278).
- `shape_line` and `LineShaper` shape text into a `PlacedLine` for `show_placed_glyphs` without HTML (#229, #230).
- `GeneratePdfOptions::show_page_numbers`, `header_text`, `footer_text` and `skip_first_page` draw headers, footers and page numbers.
- The features `text_layout_hyphenation_all` and `html_hyphenation_all` hyphenate all 82 languages.
- `web/minimal.html` makes a PDF in the browser with two wasm calls.

### Changed

- **Breaking:** `FormXObject` has `ops`, `bbox` and `resources` instead of `bytes`, and its JSON changes.
- `text_layout_hyphenation` and `html` hyphenate English (US) only.
- Reading `/Pattern cs /P1 scn` gives `Op::SetFillPattern` or `Op::SetOutlinePattern` instead of a black fill.
- `PdfResources` and `PageState` have new fields for patterns, and `PageState` has `untracked_saves` and `untracked_marked_content`.
- `Mm` and `Pt` order by `f32::total_cmp` and NaN equals NaN. `Px` addition and subtraction saturate (#292).
- `RawImage::encode_to_bytes`, `apply_dithering` and `resize_to_fit_size` return `Err` for a pixel buffer of the wrong length instead of panicking.
- `xml_to_pdf_pages` and `xml_to_pdf_pages_debug` return `Err` for an invalid page size.
- A page of a parsed document that cannot be read becomes an empty page with a warning.
- `save` warns when a variable font added with `add_font` is embedded at its default instance.
- `PdfConformance::must_have_icc_profile` is `true` for PDF/X-1a, and `must_have_xmp_metadata` is `true` for PDF/A.
- The PDF/A level `a` variants write conformance `B` and warn that level `a` needs tagged structure.
- The crates.io package excludes `web/`, `docs/` and `ppdf/`.

### Removed

- **Breaking:** the `font_embedding` and `image_optimization` fields of `GeneratePdfOptions`. Use `PdfSaveOptions::image_optimization`.
- **Breaking:** `render_to_svg` and `render_to_svg_async` are no longer public. Use `PdfPage::to_svg` or `PdfDocument::page_to_svg`.

### Fixed

- PDF/A XMP metadata is uncompressed, has ISO 8601 dates and escaped text, and no `pdf:Trapped`.
- The output intent writes `/DestOutputProfile` under its right name.
- PDF/A files have no `/GTS_PDFXVersion`.
- `PdfConformance::is_layering_allowed` is `false` for PDF/A-1.
- Hostile PDFs, fonts, CMaps, images and dates no longer make the parser panic, loop, overflow the stack or run out of memory.
- Saving no longer panics when every bookmark points at a missing page.
- Simple TrueType fonts without a Unicode cmap keep their glyphs through parse and save.
- Simple fonts with an embedded CFF program survive parse and save.
- Text in simple fonts follows the font's `/Encoding`.
- `to_svg` applies nested `cm` transforms.
- The SVG output escapes every string from the PDF, so a crafted PDF cannot inject attributes or scripts. Links with unsafe schemes are left out.

### Documentation

- The public API documentation is rewritten in plain language, with a guide at the crate root.
- `docs/HTML.md` lists the HTML and CSS that `from_html` supports. It replaces `SYNTAX.md`.
- `docs/API.md` documents all seven functions of the wasm API.

## 0.12.14 - 2026-11-21

### Added

- `ParsedFont::from_shared_bytes` builds a font from an `Arc<[u8]>` without copying it.

## 0.12.13 - 2026-11-19

### Added

- `from_html` supports `float: footnote`, with the `footnote` counter and `@page { @footnote { ... } }` styling.
- `--azul-margin-note: outside` places an absolutely positioned box in a multi-column block outside the block.

### Changed

- Update azul-css, azul-core and azul-layout to 0.0.20.

### Fixed

- Repeated table heads show their text on continuation pages.

## 0.12.12 - 2026-11-19

### Changed

- Update azul-css, azul-core and azul-layout to 0.0.19.

### Fixed

- `text-align: justify` no longer stretches a line that ends in a forced break such as `<br>`.

## 0.12.11 - 2026-11-18

### Changed

- `from_html` uses less memory. The output is unchanged (#301).

## 0.12.10 - 2026-11-18

### Added

- The `forms` module: `parse_form_fields`, `fill_form` and `fields_svg` read, fill, flatten and draw AcroForm fields (#300).
- `text_boxes` words record their standard font, fill color and whether they are invisible (#300).
- `show_placed_glyphs` and `PlacedGlyph` write glyphs where an external text layout placed them (#297).
- `actual_text_span` returns the `/ActualText` span that the HTML renderer writes around glyph runs (#297).

### Changed

- Update azul-css, azul-core and azul-layout to 0.0.18 (#299).

### Fixed

- SVG `<path>` in `from_html` draws its strokes and clips its fills (#298, #299).
- The SVG renderer draws cubic curves and shapes under a `cm` transform correctly (#300).
- `re` in a parsed PDF appends a closed rectangle to the path (#300).
- Text in synthetic bold is filled and stroked (#300).
- `/ToUnicode` keeps the text of a glyph that is also shown without text (#297).

## 0.12.9 - 2026-11-11

### Added

- `optimize_images` re-encodes the pictures of a finished PDF, and `optimize_text` drops redundant `/ActualText` spans (#290).
- `bridge::referenced_image_srcs` lists the `<img src>` values the laid out pages draw (#290).
- The `multiple_fonts` example switches between faces of a CJK font collection (#283).

### Changed

- Update azul-css, azul-core and azul-layout to 0.0.17 (azul#476, #290).
- `from_html*`, `xml_to_pdf_pages` and `add_xml_to_document` decode and embed only the pictures the pages draw (#290).
- A missing or undecodable picture that a page shows is a warning instead of an error (#290).
- Black-and-white pictures are written with 1 bit per pixel (#290).
- Smaller content streams: one text object per line, and `optimize` skips repeated font and color settings and joins `/ActualText` spans (#288, #289).

### Fixed

- `from_html` returns `Err` when the HTML cannot be read instead of an empty document (#294).
- `PdfPage::to_svg` draws shaped text as in the PDF, so Arabic joins and ligatures render (#293).
- CID-keyed CFF fonts read from a PDF keep their glyph widths (#293).
- HTML text and inline backgrounds honor color alpha (#287).
- `RawImage::optimize` keeps the tone of a dithered image that is scaled down (#290).
- Bookmarks on the same page keep their insertion order (#282).
- The bundled standard fonts have a space glyph (#288, #289).
- A table that overflows a page fills every non-final page (azul#478, #291).

## 0.12.8 - 2026-09-04

### Changed

- Update rust-fontconfig to 5 and azul to 0.0.16. HTML font fallback picks fonts per script (#286).
- Fix wasm and `--no-default-features --features text_layout` builds broken by azul 0.0.15 (azul#465, #286).
- `build_font_pool` with a generic family such as `monospace` scans more fonts (#286).

### Fixed

- Font fallback uses the embedded standard fonts only for characters they have glyphs for (#286).

## 0.12.7 - 2026-08-29

### Changed

- Allow rust-fontconfig 4.6.

### Fixed

- The `optimize` save option compresses page content and embedded fonts (#284).
- Remove compiler warnings in reduced-feature builds such as `--no-default-features --features gif` (#285).

## 0.12.6 - 2026-08-17

### Changed

- HTML to PDF honors `break-inside: avoid`, `widows`, `orphans`, keeps table rows whole and repeats `<thead>` on continuation pages. Pages can break earlier than before.
- Use the published azul 0.0.14 crates.
- Allow rust-fontconfig 4.5 and later 4.x releases.

## 0.12.5 - 2026-07-29

### Changed

- Use the published azul 0.0.13 crates and require rust-fontconfig 4.4.9.

### Fixed

- HTML resolves `font-family: Helvetica`, Arial, Times New Roman, Courier and the other standard PDF font names to the embedded fonts.
- The generic families `serif`, `sans-serif` and `monospace` prefer installed fonts over the embedded ones. Fonts you pass in win over a built-in of the same name.
- `font-weight: bold` uses Helvetica-Bold instead of the regular face.

## 0.12.4 - 2026-07-23

### Fixed

- Text selection in Chrome and Edge spans whole lines of text from the HTML and layout pipelines.

## 0.12.3 - 2026-07-23

### Fixed

- CID-keyed CFF fonts such as NotoSansJP draw the right glyphs in Chrome and poppler (#280, #281).
- `ParsedFont::from_bytes` reads these fonts back (#281).

## 0.12.2 - 2026-07-23

### Changed

- Update azul to 0.0.12 and require rust-fontconfig 4.4.7.
- Remove the `agg-rust-azul` `<1.0.3` pin from the `svg` feature.

### Fixed

- Latin body text in HTML no longer resolves to a CJK font.

## 0.12.1 - 2026-07-18

### Added

- `CidCMap` parses the code to CID CMaps in a Type0 font's `/Encoding`.
- `PdfPage::extract_text_boxes` and `PdfDocument::extract_text_boxes` return page, line, word and glyph boxes with their text.

### Changed

- `PdfDocument::parse` decodes Type0 text through the font's `/Encoding` CMap. Predefined CJK CMaps and vertical writing still warn.
- Update azul-css and azul-core to 0.0.10 and azul-layout to 0.0.11, which no longer aborts on browser wasm.

## 0.12.0 - 2026-07-18 [YANKED]

Yanked from crates.io because the version bump was not warranted. Its changes are included in later
0.12.x releases, so use the latest 0.12.x instead.

### Added

- Saving warns about text operations outside `Op::StartTextSection` and `Op::EndTextSection`, the usual cause of a blank PDF (#254).
- Parsing warns about a Type0 font with a non-Identity-H `/Encoding`.
- `no_auto_scale` on `Op::UseXobject` transforms.
- WASM API: `Pdf_RegisterFonts` and `Pdf_DecodeImage`.
- A rebuilt wasm demo.

### Changed

- Raw pixel data serializes as base64 (`{"u8b64": ...}`). The array form still parses.
- The wasm API returns an error envelope when the response cannot be serialized.
- SVG `<text>` without a resolvable font-family logs a warning instead of being dropped.
- Use the published azul-layout 0.0.10, and pin `agg-rust-azul` below 1.0.3 for the `svg` feature.

### Fixed

- CID-keyed CFF fonts such as NotoSansJP draw the right glyphs in Acrobat and Preview (#280).
- Parsed Identity-H text from Adobe, dvipdfmx and similar tools renders correctly.
- Font dictionaries follow the PDF specification for subset tags, `/FontName`, `/CIDToGIDMap`, `.ttc` faces and ToUnicode.
- Ligatures and other substituted glyphs in subset fonts render correctly.
- HTML inline-span backgrounds no longer cover their text, and custom `font-family` names resolve.
- Embedded fonts named `F1` to `F14` are no longer mistaken for standard fonts.
- Text extraction decodes simple and Type0 fonts correctly.
- Parsing keeps Form XObjects, undecodable images, image soft masks and inherited MediaBoxes.
- Parsing round-trips the `'` and `"` operators, link annotations, layers and shadings.
- Relative `Td` and `TD` operators are read as relative positions.
- ToUnicode CMaps with single lines, multi-codepoint targets, surrogate pairs and ligatures parse.
- `PdfPage::to_svg` renders text again, and text positioned with `Td` or `T*` lands in the right place.
- SVG images keep their gradients, patterns, transparency groups and clip paths.
- `get_external_font_ids` returns the real ids.
- Saving images without an image-format feature no longer panics.

## 0.11.3 - 2026-07-18

### Changed

- Update azul-css and azul-core to 0.0.10 and azul-layout to 0.0.11, which no longer aborts on browser wasm.

## 0.11.2 - 2026-07-17

### Added

- `Svg::parse_with_fonts` uses your fonts for SVG `<text>`.
- `build_font_pool_with_memory_fonts` registers `rust_fontconfig` memory fonts. `printpdf::html` re-exports `rust_fontconfig`.

### Changed

- Require `time` 0.3.36 and `image` 0.25.2, and declare `rust-version = "1.88"`.
- Use weezl 0.2, require rust-fontconfig below 4.5 and drop unused wasm dependencies.
- `unix_timestamp` and `from_unix_timestamp` give the same result on every target.

### Fixed

- 0.11.0 and 0.11.1 could not be installed with `time` below 0.3.48 (#279). printpdf no longer enables lopdf's `time` feature.
- `PdfDocument::parse` no longer panics on a non-ASCII `/CreationDate`.
- A malformed `/ToUnicode` bfrange no longer panics or runs out of memory.
- PDF/A and PDF/X XMP dates have zero-padded months.
- wasi builds no longer import browser canvas functions.

## 0.11.1 - 2026-07-14

### Changed

- Require rust-fontconfig 4.4.5, so printpdf links one copy of allsorts.

## 0.11.0 - 2026-07-14

### Changed

- **Breaking:** `LineDashPattern` is `{ offset: f32, pattern: SmallVec<[f32; 8]> }`, a dash array of any length. Build one with `LineDashPattern::new` or `LineDashPattern::solid` (#262, #263).
- **Breaking:** without `text_layout`, `FontParseWarning` is a struct, so `ParsedFont::from_bytes` has the same signature with and without the feature (#260).
- **Breaking:** update lopdf to 0.44 and allsorts-azul to 0.17. Both appear in the public API.
- printpdf builds against its published dependencies. The `[patch]` section caused the empty fonts of 0.10.0 (#277).

### Fixed

- The HTML renderer no longer crashes on native targets.
- The HTML renderer no longer aborts when no used glyph is in the font's cmap.
- External fonts render without `text_layout`, and `PdfDocument::parse` reads them back (#258).
- FontDescriptor `/ItalicAngle`, `/Flags` and `/StemV` come from the font (#271).
- wasm builds work with the lopdf update.

### Security

- Update lopdf to 0.44, which fixes RUSTSEC-2026-0187 (#272, #275).

## 0.10.1 - 2026-07-14

If you are on 0.10.0, upgrade: in that release every external font embeds as an empty `/FontFile2`.

### Added

- `printpdf::font::AzulParsedFont` re-exports `azul_layout::ParsedFont`.

### Changed

- `printpdf::ParsedFont` is a printpdf newtype over `azul_layout::ParsedFont` with `Deref`. `into_inner()` and `as_azul()` return the azul face.
- `text_layout` pulls in `rust-fontconfig`.

### Fixed

- External fonts embed their font data again.
- Subset fonts draw their first glyph instead of `.notdef`.
- CFF/OpenType fonts are embedded with the right font subtype.
- Non-ASCII text in built-in fonts copies and searches correctly (#273).
- Text drawn with the `'` and `"` operators uses the selected font.
- A font that cannot be embedded raises an error and is left out.

## 0.10.0 - 2026-07-06

External fonts embed as an empty `/FontFile2` in this release. Use 0.10.1 or later.

### Added

- Gradient fills: `PdfDocument::add_shading`, `Op::PaintShading`, `Shading`, `ShadingGeometry`, `GradientStop` and `ShadingId`.
- HTML: `<img src>` images, CSS linear and radial gradients, opacity and alpha colors.
- HTML: text runs carry `/ActualText`, so copy and paste use the real text.

### Changed

- **Breaking:** the HTML layer uses azul 0.0.8 and 0.0.9. The trait-based XML component system is replaced by azul's `ComponentDef` and `ComponentMap` (#268).
- `PdfDocument::with_pages` replaces the existing pages instead of appending (#224). Use `append_document` to merge documents.
- Without `text_layout`, `ParsedFont::from_bytes` takes the font index as `usize` (#260).
- Require rust-fontconfig 4.4.4. The `html` feature no longer depends on `kuchiki`.

### Fixed

- Font subsetting runs again (#250).
- Subset fonts no longer draw scrambled text.
- Rectangles honor their `PaintMode` (#259).
- FontDescriptor `Ascent`, `Descent`, `FontBBox` and `CapHeight` are correct (#271).
- A font is embedded even when a glyph's character cannot be looked up (#261).
- `Rect::to_array` no longer rounds media, trim and crop boxes (#253).
- Parsing accepts XObject references to stream objects (#216).
- ExtGState fill and stroke alpha are no longer swapped.
- HTML: border widths and radii have the right size, clip regions are written, and one-sided borders have no round caps.

## 0.9.1 - 2026-02-17

### Added

- `PdfDocument::append_document`, `insert_document` and `page_count` merge PDFs.
- `PdfDocument::from_html_with_cache`, `from_html_debug` and `from_html_debug_with_cache`, and `SharedFontPool` to reuse parsed fonts.
- The `html_multithreaded` feature loads fonts on several threads (not on WASM).
- HTML: underline, strikethrough and overline.

### Changed

- HTML: `xml_to_pdf_pages` and its debug variant convert PDF points to CSS pixels.
- Depend on azul 0.0.7 and rust-fontconfig 2.0.0 from crates.io. rust-fontconfig's `multithreading` feature is off by default, use `html_multithreaded`.
- The HTML path runs on WASM.

### Fixed

- External fonts without `text_layout` show in PDF readers (#258).
- HTML pages with only backgrounds are skipped.
- The SVG renderer shows glyph-id text instead of `[N glyphs]`.

## 0.9.0 - 2026-01-29

### Added

- OpenType (CFF) fonts can be embedded and subset (#215).
- `PdfDocument::extract_text` and `PdfDocument::to_lopdf_document`.
- `Op::SetFont`, `Op::ShowText`, `Op::DrawRectangle`, `Op::BeginOptionalContent`, `Op::EndOptionalContent`, `Op::EndMarkedContentWithProperties`, `PdfFontHandle`, `TextItem::GlyphIds` and `Codepoint`.
- `Rect` has optional `mode` and `winding_order` fields and `Rect::from_xywh`.
- `PdfFont`, `PrintpdfFontMeta` and `FontEmbeddingMode`.
- Features `images`, `svg` and `text_layout_hyphenation`.
- Parsing: marked content, embedded Type1 fonts and the CMYK `k` and `K` operators.

### Changed

- **Breaking:** `Op::SetFont` and `Op::ShowText` replace `Op::WriteText`, `WriteTextBuiltinFont`, `WriteCodepoints`, `WriteCodepointsWithKerning`, `SetFontSize` and `SetFontSizeBuiltinFont`.
- **Breaking:** `Op::EndLayer` has no `layer_id`, and `Op::BeginMarkedContentWithProperties` takes one `DictItem`.
- **Breaking:** `PdfResources` fonts are `PdfFont` values.
- **Breaking:** the `image` and `svg2pdf` dependencies are optional. `RawImage::decode_from_bytes` needs the `images` feature and the `svg` module needs the `svg` feature.
- HTML to PDF uses azul-layout's text layout, with new borders, pagination, text clipping and hyphenation.
- With `text_layout`, `ParsedFont`, `OwnedGlyph`, `FontType`, `FontMetrics` and `PdfFontParseWarning` are re-exported from azul-layout.
- Dependencies: lopdf 0.39, allsorts 0.16 and azul 0.0.6 from crates.io.

### Removed

- **Breaking:** `PdfDocument::from_html_async`, `PdfDocument::shape_text` and `PdfResources::shape_text`. Use the `text_shaping` module.
- The `PrepFont` trait and printpdf's own glyph outline types. They come from azul-layout.

### Fixed

- Document info strings are written as UTF-16BE (#237).
- `/ToUnicode` maps to Unicode instead of CIDs.
- `Rect::to_polygon` treats `y` as the bottom edge (#233, #234).
- Bookmarks, the PDF version header and the default image quality.
- Parsing: Type0 `/BaseFont` detection, and `re` no longer fills by default.

## 0.8.2 - 2025-03-20

### Added

- Text shaping: `TextShapingOptions`, `TextAlign`, `ShapedText`, `ShapedLine`, `ShapedWord`, `PdfDocument::shape_text` and `ShapedText::get_ops`.

### Changed

- Return to lopdf 0.35.

### Removed

- **Breaking:** `TextMatrix::Rotate`. Use `TextMatrix::TranslateRotate` (#152).

### Fixed

- Unicode bookmark titles (#188).
- Date parsing.
- Glyph widths of glyphs that fail to parse.

## 0.8.1 - 2025-03-18

### Changed

- Update lopdf to 0.36.

## 0.8.0 - 2025-03-17

The API was rewritten. Code written against 0.7.x needs porting.

### Added

- Reading PDFs: `PdfDocument::parse`, `parse_async` and `PdfPage::extract_text`.
- `PdfDocument::from_html` and `from_html_async` convert HTML to PDF (`html` feature, experimental).
- `PdfDocument::page_to_svg`, `page_to_svg_async` and `PdfPage::to_svg` render a page to SVG.
- `PdfDocument::save`, `save_async` and `save_writer`.
- `PdfSaveOptions` with `optimize`, `subset_fonts`, `secure` and `image_optimization`.
- A WASM API and web demo. The document types implement serde `Serialize` and `Deserialize`.
- `/ToUnicode` CMap generation and parsing.

### Changed

- **Breaking:** a new API built on `PdfDocument::new`, `PdfPage::new` and `Op` values. `PdfDocumentReference`, `PdfLayerReference` and the other reference types are gone (#190).
- **Breaking:** the features `embedded_images`, `font_subsetting`, `annotations`, `logging`, `less-optimization`, `svg`, `jpeg_rayon` and `dxt` are removed. The default feature is `html`.
- Dependencies: lopdf 0.35, image 0.25, svg2pdf 0.13 and allsorts-subset-browser 0.16. `owned_ttf_parser` is dropped.

## 0.7.0 - 2024-01-24

### Added

- `PdfLayerReference::add_rect`. `Rect::with_mode` sets a paint mode and winding order, so a rectangle can clip (#163).
- `WindingOrder::get_fill_stroke_op`.
- Images with an alpha channel get a soft mask.
- The `js-sys` feature, on by default, so WASM builds can opt out of js-sys (#162).

### Changed

- **Breaking:** `PolygonMode` is renamed `PaintMode`, and `PaintMode` and `WindingOrder` moved to `printpdf::path`.
- **Breaking:** `Rect` has new public fields `mode` and `winding`.
- Dependencies: owned_ttf_parser 0.19, svg2pdf 0.8, usvg 0.35, pdf-writer 0.9.

### Fixed

- PDF timestamps use the month number and the date's UTC offset (#164).

## 0.6.0 - 2023-09-13

### Added

- Link annotations: `LinkAnnotation` and `PdfLayerReference::add_link_annotation`.
- `PdfPageReference::extend_with` adds raw lopdf dictionary entries to a page.
- Font subsetting behind the `font_subsetting` feature, or per font with `add_external_font_with_subsetting` and `add_external_font_data_with_subsetting`.
- `Ord` and `Eq` for `Pt` and `Mm`, and `Clone` for `Svg`.

### Changed

- **Breaking:** `Mm`, `Pt`, color components and the numeric drawing parameters use `f32` instead of `f64`.
- **Breaking:** `Line` no longer has `has_fill`, `has_stroke`, `is_clipping_path` or their setters, and `PdfLayerReference::add_line` replaces `add_shape`. Filled and clipping shapes use the new `Polygon` and `add_polygon`.
- Edition 2021. lopdf 0.31 and time 0.3.25, which drops the stdweb dependency (#146).

### Fixed

- Embedded fonts: every glyph is in the width table, fonts without `€` can be subset, and unused fonts are left out (#134, #136).
- Subsetting errors no longer panic.
- The WASM build (#135).

## 0.5.3 - 2022-08-20

### Added

- `PdfMetadata`, the document info dictionary and XMP metadata have `author`, `creator`, `producer`, `keywords`, `subject` and `identifier`, with matching `with_*` methods on `PdfDocumentReference` (#118).

### Changed

- `PdfDocumentReference::with_title` returns `Self`.
- Update image to 0.24.3 (#124, #125).

## 0.5.2 - 2022-03-10

### Changed

- Enable all features on docs.rs.

## 0.5.1 - 2022-02-13

### Changed

- **Breaking:** `SvgParseError::Svg2PdfConversionError` carries the error message as a `String`, so `SvgParseError` is no longer `Copy`. `SvgParseError` implements `Display` and `Error`.
- **Breaking:** `SvgTransform` translations and `SvgRotation` centers are `Pt` instead of `Mm` and `Px`.

### Fixed

- `Svg::parse` reads the bounding box height and accepts fractional bounding boxes (#110, #112).

## 0.5.0 - 2021-12-18

### Added

- The `Svg` type adds SVG files to a PDF page.

### Changed

- `embedded_images` is no longer a default feature.
- The default PDF conformance no longer embeds an ICC color profile.

## 0.4.1 - 2021-09-19

### Added

- `PdfDocument::save_to_bytes()` (#101).

## 0.4.0 - 2021-06-24

### Changed

- Re-release of 0.3.4 to fix semver breakage. No other changes.

## 0.3.4 - 2020-12-16

### Added

- Bookmarks and clipping paths.
- `PdfDocumentReference::with_creation_date` (#71).
- The `FontData` trait for custom font backends, with `add_external_font_data` and `ExternalFont::with_font_data`.

### Changed

- **Breaking:** the default `PdfConformance` no longer requires XMP metadata or an embedded ICC profile.
- **Breaking:** text state operators take `f64` instead of `i64`.
- Output is reproducible.

### Removed

- The `Error::description` implementations.

## 0.3.3 - 2020-10-17

### Added

- `write_codepoints` and `write_positioned_codepoints` on `PdfLayerReference`.
- The `less-optimization` feature turns off some compression in release builds.
- `wasm32-unknown-unknown` support.
- `Div` for `Mm`, `Pt` and `Px`, and `From` conversions for `Pt` and `Mm`.
- JPEG images are written with the `DCTDecode` filter.

### Changed

- `PdfDocument::new` accepts different string types for the title and the initial layer name.
- Update lopdf to 0.26.

### Fixed

- Non-ASCII characters in built-in fonts (#30).

## 0.3.2 - 2020-02-28

### Fixed

- The width list in the font descriptor.

## 0.3.1 - 2020-02-26

### Changed

- Update dependencies.

### Fixed

- Fonts on iOS and macOS.

## 0.3.0 - 2020-01-03

### Added

- `PdfDocument::empty`.

### Changed

- Update `rusttype` to 0.8.2, which breaks semver for older compilers.
- Update `time` to 0.2.1.

## 0.2.12 - 2019-09-12

### Changed

- Update `image` to 0.22.

## 0.2.11 - 2019-08-14

### Changed

- Update `lopdf` (#27).

## 0.2.10 - 2018-10-06

### Added

- `ColorType::Palette` for indexed colors.

### Changed

- **Breaking:** creating an image from a `DynamicImage` no longer returns a `Result`.
- Update `image` to 0.20.

## 0.2.9 - 2018-09-19

### Added

- Create images from an `image::DynamicImage`.

### Changed

- **Breaking:** the `image` formats ico, tga, hdr, dxt and webp are off by default. Enable `jpeg_rayon` for faster JPEG decoding.
- The `image` dependency is optional.
- Update `lopdf` to 0.17, which drops the `chrono` dependency.

### Removed

- The `rand` dependency.

## 0.2.8 - 2018-08-03

### Fixed

- Embedded TTF fonts display in the Firefox PDF viewer.

## 0.2.7 - 2018-08-03

### Fixed

- Character maps of embedded fonts (#20).

## 0.2.6 - 2018-04-29

### Added

- `rusttype::Error` is re-exported.

### Changed

- **Breaking:** simple error enums replace the `error-chain` errors.
- Update `image` to 0.19.0 and `rand` to 0.5.0.

### Removed

- The unused `FontError`.

## 0.2.5 - 2018-03-22

### Added

- `Pt` and `Mm` can be multiplied and divided by `f64`.
- `utils::calculate_points_for_rect` and `utils::calculate_points_for_circle`.

### Fixed

- Word spacing of 0.2.3 and 0.2.4.

## 0.2.4 - 2018-02-13

### Changed

- Update dependencies, because `rusttype` was yanked and 0.2.3 no longer builds.

## 0.2.3 - 2018-02-12

### Changed

- Use `rusttype` instead of freetype, so printpdf builds on Windows without setup.
- **Breaking:** units are typed. Use `Pt(f64)`, `Mm(f64)` or `Px(f64)` instead of `f64`.
- **Breaking:** `Line` has no `new()` function. Build it with `Line { has_stroke: true, ... }`.

### Removed

- **Breaking:** the `mm_to_pt!` and `pt_to_mm!` macros. Convert between the unit types instead.

### Fixed

- Character spacing.

## 0.2.2 - 2018-02-05

### Changed

- `PdfDocument::save()` needs only `T: Write` instead of `T: Write + Seek`.

### Removed

- The SVG functionality, which did not work.
- The `num` dependency.

## 0.2.1 - 2017-11-27

### Added

- `PdfDocument` implements `Clone`, so one document can be written to several outputs.
- `CustomPdfConformance` can turn off the ICC profile embedding.

### Changed

- **Breaking:** `document.save()` needs a `BufWriter`.
- `set_outline_thickness` accepts floating-point units.
