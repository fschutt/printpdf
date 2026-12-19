//! Writing a [`PdfDocument`] as PDF bytes.
//!
//! A PDF file is a header, a list of numbered objects (dictionaries, arrays, streams, ...), a
//! cross-reference table that says where each object starts, and a trailer that names the root
//! object, the *catalog*. The pages hang off the catalog, and each page has a *content stream*:
//! the drawing operators of the page. [`crate::deserialize`] describes the layout in more detail.
//!
//! Saving builds a [`lopdf`] document from the [`PdfDocument`] and lets lopdf write it (version
//! 1.3, or 1.4 and 1.7 for PDF/A-1 and PDF/A-2; classic cross-reference table):
//!
//! - One resource dictionary with the fonts, XObjects, ExtGState dictionaries, shadings and patterns of the
//!   document is shared by all pages. A form XObject ([`XObject::Form`]) is written as a form
//!   stream of its own, with a `/Resources` dictionary built from its own fonts (subset to the
//!   glyphs it uses), nested XObjects, graphics states, shadings and patterns.
//! - A tiling pattern is written as a stream with resources of its own, like a form, and a
//!   shading pattern as a dictionary. [`Op::SetFillPattern`] becomes `/Pattern cs /Name scn`.
//!   The color of an uncolored tiling pattern needs a `[/Pattern /DeviceRGB]` color space, which
//!   is added to the `/ColorSpace` resources of the scope.
//! - Each [`PdfPage`](crate::PdfPage) becomes a page object with its boxes, a content stream
//!   translated from its [`Op`]s, and an `/Annots` array built from its
//!   [`Op::LinkAnnotation`]s.
//! - Embedded fonts are written as composite (Type0) fonts with Identity-H encoding, a `/W`
//!   width array and a ToUnicode CMap, so that the text can be searched and copied. Only fonts
//!   that a page uses are written, and by default only the glyphs that are used (see
//!   [`PdfSaveOptions::subset_fonts`]). The 14 standard fonts are written as plain Type1 fonts
//!   with WinAnsi encoding, or, when the conformance level requires embedded fonts (PDF/A and
//!   PDF/X), as TrueType fonts with the glyphs embedded and the same encoding.
//! - Layers become optional content groups, bookmarks become the outline, and the conformance
//!   level of the metadata decides whether an output intent with an ICC profile and an XMP
//!   metadata stream are added. After the pages are written, the save also looks at what the file
//!   uses and warns when the standard does not allow it (see [`crate::conformance`]).
//! - The trailer gets the document information and a random file identifier.
//!
//! [`PdfSaveOptions`] controls compression, font subsetting and image optimization.
//! [`PdfDocument::save`] is the usual entry point.
//!
//! # Examples
//!
//! ```
//! use printpdf::*;
//!
//! let mut doc = PdfDocument::new("Saved");
//! doc.pages.push(PdfPage::new(Mm(210.0), Mm(297.0), vec![]));
//!
//! let mut warnings = Vec::new();
//! let opts = PdfSaveOptions { subset_fonts: false, ..Default::default() };
//! let bytes = doc.save(&opts, &mut warnings);
//! assert!(bytes.starts_with(b"%PDF-"));
//! ```

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    io::Write,
};

use lopdf::{
    content::Operation as LoOp,
    Dictionary as LoDictionary,
    Object::{self, Array, Dictionary, Integer, Name, Null, Reference, String as LoString},
    Stream as LoStream,
    StringFormat::{Hexadecimal, Literal},
};
use serde_derive::{Deserialize, Serialize};

mod form_xobject;
mod pattern;
mod standards;
use form_xobject::{write_xobjects, SaveScope};
use pattern::{pattern_color_space_dict, write_patterns};

use crate::{
    color::IccProfile,
    font::ParsedFont,
    form_walk::inheriting_streams,
    Actions, BuiltinFont, Color, ColorArray, Destination, FontId, IccProfileType,
    ImageOptimizationOptions, Line, LinkAnnotation, Op, PaintMode, PdfDocument,
    PdfDocumentInfo, PdfResources, PdfWarnMsg, Polygon, TextItem, XObject,
    XObjectId,
};

/// Options for [`PdfDocument::save`](crate::PdfDocument::save) and the other ways of writing a
/// document.
///
/// Serialized to JSON with snake_case field names (`subset_fonts`, `image_optimization`).
// Clients depend on the snake_case names: do not add `rename_all = "camelCase"`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, PartialOrd)]
pub struct PdfSaveOptions {
    /// Makes the file smaller (default `true`): streams that have no filter are compressed with
    /// Flate, runs of absolutely positioned glyphs are merged into one text operator, and the
    /// `/ActualText` of text whose glyphs already read as it is dropped. Compression only
    /// happens when the file is written; [`PdfDocument::to_lopdf_document`] returns streams
    /// uncompressed. Set to `false` for a file that is easier to inspect.
    #[serde(default = "default_optimize")]
    pub optimize: bool,
    /// Embeds only the glyphs of each font that the document uses (default `true`), which keeps
    /// the file small, as some CJK fonts are very large. With `false`, or for a font that cannot
    /// be subset (a warning is pushed), the whole font is embedded. Subsetting needs the
    /// `text_layout` feature.
    #[serde(default = "default_subset_fonts")]
    pub subset_fonts: bool,
    /// Leaves out [`Op::Unknown`] operators when writing (default `true`). A parsed PDF's
    /// operators that have no [`Op`] of their own are kept as `Op::Unknown`; with `false` they
    /// are written back as they were.
    #[serde(default = "default_secure")]
    pub secure: bool,
    /// How images are re-encoded when written. `Some` by default, with the defaults of
    /// [`ImageOptimizationOptions`]; `None` writes images as they are. Needs the `images`
    /// feature; without it images are written as plain Flate-compressed pixels and this field is
    /// ignored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_optimization: Option<ImageOptimizationOptions>,
}

const fn default_optimize() -> bool {
    true
}
const fn default_subset_fonts() -> bool {
    true
}
const fn default_secure() -> bool {
    true
}

impl Default for PdfSaveOptions {
    fn default() -> Self {
        Self {
            optimize: default_optimize(),
            subset_fonts: default_subset_fonts(),
            secure: default_secure(),
            image_optimization: Some(ImageOptimizationOptions::default()),
        }
    }
}

/// Creates the lopdf document and its shared `/XObject` resource dictionary, which holds every
/// image and form XObject of `pdf` (images are encoded with `opts.image_optimization`).
pub fn init_doc_and_resources(
    pdf: &PdfDocument,
    opts: &PdfSaveOptions,
) -> (lopdf::Document, lopdf::Dictionary) {
    let mut warnings = Vec::new();
    let streams = document_streams(pdf);
    let fonts = fonts_to_save(
        &pdf.resources.fonts.map,
        &streams,
        pdf.metadata.info.conformance.must_embed_fonts(),
    );
    let (font_infos, _) =
        prepare_fonts_for_streams(&fonts, &streams, opts.subset_fonts, &mut warnings);
    write_document_xobjects(pdf, opts, &font_infos, &mut warnings)
}

/// The content streams that name the fonts of the document: the pages, and the forms that have
/// no resources of their own.
fn document_streams(pdf: &PdfDocument) -> Vec<&[Op]> {
    let mut streams: Vec<&[Op]> = pdf.pages.iter().map(|page| page.ops.as_slice()).collect();
    streams.extend(inheriting_streams(&pdf.resources));
    streams
}

/// A new lopdf document and the `/XObject` dictionary with every XObject of `pdf` written to it.
/// A form that has no resources of its own writes its text with `font_infos`.
fn write_document_xobjects(
    pdf: &PdfDocument,
    opts: &PdfSaveOptions,
    font_infos: &BTreeMap<FontId, RuntimeFontInfo>,
    warnings: &mut Vec<PdfWarnMsg>,
) -> (lopdf::Document, lopdf::Dictionary) {
    let mut doc = lopdf::Document::with_version("1.3");
    doc.reference_table.cross_reference_type = lopdf::xref::XrefType::CrossReferenceTable;

    let scope = SaveScope {
        font_infos,
        xobjects: &pdf.resources.xobjects.map,
        depth: 0,
        must_embed_fonts: pdf.metadata.info.conformance.must_embed_fonts(),
    };
    let global_xobject_dict =
        write_xobjects(&mut doc, &pdf.resources.xobjects.map, &scope, opts, warnings);

    (doc, global_xobject_dict)
}

/// Writes `pdf` as a PDF file to `writer`, which is what [`PdfDocument::save_writer`] does.
///
/// With `opts.optimize`, streams are compressed and redundant `/ActualText` is dropped before
/// writing. Problems are pushed to `warnings`; errors of `writer` are ignored.
pub fn serialize_pdf<W: Write>(
    pdf: &PdfDocument,
    opts: &PdfSaveOptions,
    mut writer: &mut W,
    warnings: &mut Vec<PdfWarnMsg>,
) {
    let mut doc = to_lopdf_doc(pdf, opts, warnings);
    if opts.optimize {
        // the /ActualText of text whose glyphs read as it anyway (see optimize.rs)
        crate::optimize::drop_redundant_actual_text(&mut doc);
        doc.compress();
    }

    let _ = doc.save_to(&mut writer);
}

/// Builds the lopdf document for `pdf` without compressing or writing it, which is what
/// [`PdfDocument::to_lopdf_document`] does.
pub fn to_lopdf_doc(
    pdf: &PdfDocument,
    opts: &PdfSaveOptions,
    warnings: &mut Vec<PdfWarnMsg>,
) -> lopdf::Document {
    // The fonts are prepared first: a form without resources of its own is written with them.
    let streams = document_streams(pdf);
    let fonts = fonts_to_save(
        &pdf.resources.fonts.map,
        &streams,
        pdf.metadata.info.conformance.must_embed_fonts(),
    );
    let (font_infos, subset_fonts) =
        prepare_fonts_for_streams(&fonts, &streams, opts.subset_fonts, warnings);
    #[cfg(feature = "text_layout")]
    for (font_id, font_info) in &font_infos {
        warnings.extend(crate::variable_font::unresolved_variation_warning(font_id, &font_info.parsed_font));
    }
    let (mut doc, global_xobject_dict) =
        write_document_xobjects(pdf, opts, &font_infos, warnings);
    let pages_id = doc.new_object_id();
    let mut catalog = LoDictionary::from_iter(vec![
        ("Type", "Catalog".into()),
        ("PageLayout", "OneColumn".into()),
        ("PageMode", "UseNone".into()),
        ("Pages", Reference(pages_id)),
    ]);

    // Layers become optional content groups listed in the catalog's /OCProperties; `layer_ids`
    // maps each layer id to its group's object id.
    let layer_ids = if !pdf.resources.layers.map.is_empty() {
        let map = pdf
            .resources
            .layers
            .map
            .iter()
            .map(|(id, layer)| {
                let usage_ocg_dict = LoDictionary::from_iter(vec![
                    ("Type", Name("OCG".into())),
                    (
                        "CreatorInfo",
                        Dictionary(LoDictionary::from_iter(vec![
                            ("Creator", LoString(layer.creator.clone().into(), Literal)),
                            ("Subtype", Name(layer.usage.to_string().into())),
                        ])),
                    ),
                ]);
                let usage_ocg_dict_ref = doc.add_object(Dictionary(usage_ocg_dict));
                let intent_arr = Array(vec![Name("View".into()), Name("Design".into())]);
                let intent_arr_ref = doc.add_object(intent_arr);
                let pdf_id = doc.add_object(Dictionary(LoDictionary::from_iter(vec![
                    ("Type", Name("OCG".into())),
                    ("Name", LoString(layer.name.to_string().into(), Literal)),
                    ("Intent", Reference(intent_arr_ref)),
                    ("Usage", Reference(usage_ocg_dict_ref)),
                ])));
                (id.clone(), pdf_id)
            })
            .collect::<BTreeMap<_, _>>();
        let flattened_ocg_list = map.values().map(|s| Reference(*s)).collect::<Vec<_>>();
        catalog.set(
            "OCProperties",
            Dictionary(LoDictionary::from_iter(vec![
                ("OCGs", Array(flattened_ocg_list.clone())),
                (
                    "D",
                    Dictionary(LoDictionary::from_iter(vec![
                        ("Order", Array(flattened_ocg_list.clone())),
                        ("RBGroups", Array(vec![])),
                        ("ON", Array(flattened_ocg_list)),
                    ])),
                ),
            ])),
        );
        Some(map)
    } else {
        None
    };

    // Embedded fonts (subset if enabled) first, then the standard fonts that the pages use.
    let global_font_dict = write_font_dict(
        &mut doc,
        &subset_fonts,
        used_builtin_fonts(&streams),
        pdf.metadata.info.conformance.must_embed_fonts(),
        warnings,
    );
    let global_font_dict_id = doc.add_object(global_font_dict);

    let global_xobject_dict_id = doc.add_object(global_xobject_dict);

    let global_extgstate_dict_id = doc.add_object(extgstate_dict(&pdf.resources));

    let global_shading_dict_id = doc.add_object(shading_dict(&pdf.resources));

    // The patterns of the document, written against the fonts of the document.
    let global_pattern_dict = write_patterns(
        &mut doc,
        &pdf.resources.patterns.map,
        &SaveScope {
            font_infos: &font_infos,
            xobjects: &pdf.resources.xobjects.map,
            depth: 0,
            must_embed_fonts: pdf.metadata.info.conformance.must_embed_fonts(),
        },
        opts,
        warnings,
    );
    let global_pattern_dict_id =
        (!global_pattern_dict.is_empty()).then(|| doc.add_object(global_pattern_dict));
    let global_color_space_dict = pattern_color_space_dict(&streams);
    let global_color_space_dict_id =
        (!global_color_space_dict.is_empty()).then(|| doc.add_object(global_color_space_dict));

    let page_ids_reserved = pdf
        .pages
        .iter()
        .map(|_| doc.new_object_id())
        .collect::<Vec<_>>();

    // A tagged document: the structure ops of each page become marked content.
    let mut tagging = crate::structure::Tagging::new(&pdf.structure, &mut doc, warnings);

    let page_ids = pdf
        .pages
        .iter()
        .zip(page_ids_reserved.iter())
        .enumerate()
        .map(|(page_index, (page, page_id))| {
            let marked = tagging
                .as_ref()
                .map(|_| crate::structure::mark_page(&pdf.structure, page_index, &page.ops, warnings));
            let page_ops: &[Op] = marked.as_ref().map_or(&page.ops, |m| &m.ops);
            let mut page_resources = LoDictionary::new();

            // Reuse the OCG objects from the global layer map.
            if let Some(ref layer_ids) = layer_ids {
                let page_layers = page
                    .ops
                    .iter()
                    .filter_map(|op| {
                        if let Op::BeginLayer { layer_id } = op {
                            layer_ids
                                .get(layer_id)
                                .map(|ocg_obj_id| (layer_id.0.clone(), *ocg_obj_id))
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>();
                if !page_layers.is_empty() {
                    page_resources.set(
                        "Properties",
                        LoDictionary::from_iter(
                            page_layers
                                .iter()
                                .map(|(name, ocg_obj_id)| (name.as_str(), Reference(*ocg_obj_id))),
                        ),
                    );
                }
            }

            let mut links = Vec::new();
            // In a tagged document the links are objects of their own, so that the structure
            // tree can refer to them.
            let mut link_ids = Vec::new();
            let link_elements: BTreeMap<usize, crate::structure::StructId> = marked
                .as_ref()
                .map(|m| {
                    m.events
                        .iter()
                        .filter_map(|e| match e {
                            crate::structure::PageEvent::Link(id, index) => Some((*index, *id)),
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            let mut link_index = 0usize;
            for op in page_ops {
                if let Op::LinkAnnotation { link } = op {
                    let mut annot = link_annotation_to_dict(link, &page_ids_reserved);
                    if pdf.metadata.info.conformance.is_pdfa() {
                        // PDF/A: every annotation has the Print flag (bit 3) and no Hidden,
                        // Invisible or NoView flag.
                        annot.set("F", Integer(4));
                    }
                    match tagging.as_mut() {
                        Some(tagging) => {
                            if let Some(element) = link_elements.get(&link_index) {
                                annot.set("StructParent", Integer(tagging.annotation_key(*element)));
                            }
                            let id = doc.add_object(Dictionary(annot));
                            link_ids.push(id);
                            links.push(Reference(id));
                        }
                        None => links.push(Dictionary(annot)),
                    }
                    link_index = link_index.saturating_add(1);
                }
            }

            page_resources.set("Font", Reference(global_font_dict_id));
            page_resources.set("XObject", Reference(global_xobject_dict_id));
            page_resources.set("ExtGState", Reference(global_extgstate_dict_id));
            page_resources.set("Shading", Reference(global_shading_dict_id));
            if let Some(id) = global_pattern_dict_id {
                page_resources.set("Pattern", Reference(id));
            }
            if let Some(id) = global_color_space_dict_id {
                page_resources.set("ColorSpace", Reference(id));
            }

            // one text object per line instead of per glyph run (see text_merge.rs)
            let merged_ops;
            let ops = if opts.optimize {
                merged_ops = crate::text_merge::merge_text_runs(page_ops);
                &merged_ops
            } else {
                page_ops
            };
            let layer_stream = translate_operations(
                ops,
                &font_infos,
                &pdf.resources.xobjects.map,
                opts.secure,
                warnings,
            ); // Vec<u8>
            let merged_layer_stream =
                LoStream::new(LoDictionary::new(), layer_stream);

            let mut page_obj = LoDictionary::from_iter(vec![
                ("Type", "Page".into()),
                ("MediaBox", page.get_media_box()),
                ("TrimBox", page.get_trim_box()),
                ("CropBox", page.get_crop_box()),
                ("Parent", Reference(pages_id)),
                ("Resources", Reference(doc.add_object(page_resources))),
                ("Contents", Reference(doc.add_object(merged_layer_stream))),
                ("Annots", Array(links)),
            ]);
            if let (Some(tagging), Some(marked)) = (tagging.as_mut(), marked.as_ref()) {
                if let Some(key) = tagging.page_key(marked) {
                    page_obj.set("StructParents", Integer(key));
                }
                // Tab order follows the structure (PDF/UA).
                page_obj.set("Tabs", Name("S".into()));
                tagging.add_page(*page_id, marked, &link_ids);
            }

            doc.set_object(*page_id, page_obj);

            *page_id
        })
        .collect::<Vec<_>>();

    // Bookmarks point at page objects, so they are written after the pages.
    if !pdf.bookmarks.map.is_empty() {
        let bookmarks_id = doc.new_object_id();
        let mut bookmarks_sorted = pdf.bookmarks.map.iter().collect::<Vec<_>>();
        bookmarks_sorted.sort_by(|(id, v), (id2, v2)| (v.page, id).cmp(&(v2.page, id2)));
        let bookmarks_sorted = bookmarks_sorted
            .into_iter()
            .filter_map(|(k, v)| {
                let page_obj_id = page_ids.get(v.page.saturating_sub(1)).cloned()?;
                Some((k, &v.name, page_obj_id))
            })
            .collect::<Vec<_>>();

        let bookmark_ids = bookmarks_sorted
            .iter()
            .map(|(id, name, page_id)| {
                let newid = doc.new_object_id();
                (id, name, page_id, newid)
            })
            .collect::<Vec<_>>();

        // A bookmark whose page does not exist was dropped above. When all of them were
        // (for example after the pages they pointed at were removed) there is no outline.
        let first = bookmark_ids.first().map(|s| s.3);
        let last = bookmark_ids.last().map(|s| s.3);
        for (i, (_id, name, pageid, self_id)) in bookmark_ids.iter().enumerate() {
            let prev = i
                .checked_sub(1)
                .and_then(|prev| bookmark_ids.get(prev))
                .map(|s| s.3);
            let next = bookmark_ids.get(i + 1).map(|s| s.3);
            let dest = Array(vec![Reference(*(*pageid)), "XYZ".into(), Null, Null, Null]);
            let mut dict = LoDictionary::from_iter(vec![
                ("Parent", Reference(bookmarks_id)),
                ("Title", encode_text_to_utf16be(name)),
                ("Dest", dest),
            ]);
            if let Some(prev) = prev {
                dict.set("Prev", Reference(prev));
            }
            if let Some(next) = next {
                dict.set("Next", Reference(next));
            }
            doc.set_object(*self_id, dict);
        }

        if let (Some(first), Some(last)) = (first, last) {
            let bookmarks_list = LoDictionary::from_iter(vec![
                ("Type", "Outlines".into()),
                ("Count", Integer(bookmark_ids.len() as i64)),
                ("First", Reference(first)),
                ("Last", Reference(last)),
            ]);

            doc.set_object(bookmarks_id, bookmarks_list);
            catalog.set("Outlines", Reference(bookmarks_id));
            catalog.set("PageMode", LoString("UseOutlines".into(), Literal));
        }
    }

    doc.set_object(
        pages_id,
        LoDictionary::from_iter(vec![
            ("Type", "Pages".into()),
            ("Count", Integer(page_ids.len() as i64)),
            (
                "Kids",
                Array(page_ids.iter().map(|q| Reference(*q)).collect::<Vec<_>>()),
            ),
        ]),
    );

    if let Some(tagging) = tagging {
        tagging.write(&mut doc, &mut catalog, standards::claims_pdf_ua(pdf));
    }

    // Written before `standards::apply`, which warns about attachments in PDF/A-1 and PDF/A-2.
    crate::attachment::write(pdf, &mut doc, &mut catalog, warnings);

    // The output intent, the XMP metadata and the warnings of the conformance level; they
    // depend on what the objects written so far use.
    standards::apply(pdf, &mut doc, &mut catalog, warnings);

    let catalog_id = doc.add_object(catalog);
    let document_info_id = doc.add_object(Dictionary(docinfo_to_dict(&pdf.metadata.info)));
    let instance_id = crate::utils::random_character_string_32();
    let document_id = crate::utils::random_character_string_32();

    doc.trailer.set("Root", Reference(catalog_id));
    doc.trailer.set("Info", Reference(document_info_id));
    doc.trailer.set(
        "ID",
        Array(vec![
            LoString(document_id.as_bytes().to_vec(), Literal),
            LoString(instance_id.as_bytes().to_vec(), Literal),
        ]),
    );

    doc
}

/// Writes `pdf` as a PDF file into a `Vec<u8>`, which is what [`PdfDocument::save`] does.
pub fn serialize_pdf_into_bytes(
    pdf: &PdfDocument,
    opts: &PdfSaveOptions,
    warnings: &mut Vec<PdfWarnMsg>,
) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut writer = std::io::BufWriter::new(&mut bytes);
    serialize_pdf(pdf, opts, &mut writer, warnings);
    std::mem::drop(writer);
    bytes
}
/// The standard fonts that the content streams (the ops of pages or of forms) select with
/// `SetFont`.
fn used_builtin_fonts(streams: &[&[Op]]) -> BTreeSet<BuiltinFont> {
    streams
        .iter()
        .flat_map(|ops| ops.iter())
        .filter_map(|op| match op {
            Op::SetFont { font: crate::ops::PdfFontHandle::Builtin(font), .. } => Some(*font),
            _ => None,
        })
        .collect()
}

/// The fonts of a resource scope as they are saved. When every font must be embedded and the
/// feature `include_base_fonts` is on, each standard font that `streams` select and that has no
/// replacement in `fonts` (see [`crate::PdfDocument::replace_builtin_font`]) is replaced by the
/// font that printpdf bundles for it.
fn fonts_to_save<'a>(
    fonts: &'a BTreeMap<FontId, crate::font::PdfFont>,
    streams: &[&[Op]],
    must_embed_fonts: bool,
) -> Cow<'a, BTreeMap<FontId, crate::font::PdfFont>> {
    #[cfg(feature = "include_base_fonts")]
    if must_embed_fonts {
        let missing: Vec<(FontId, BuiltinFont)> = used_builtin_fonts(streams)
            .into_iter()
            .map(|font| (FontId(font.get_pdf_id().to_string()), font))
            .filter(|(id, _)| !fonts.contains_key(id))
            .collect();
        if !missing.is_empty() {
            let mut fonts = fonts.clone();
            for (id, font) in missing {
                if let Some(bundled) = crate::font::bundled_font(font) {
                    fonts.insert(id, crate::font::PdfFont::new(bundled));
                }
            }
            return Cow::Owned(fonts);
        }
    }
    #[cfg(not(feature = "include_base_fonts"))]
    let _ = (streams, must_embed_fonts);
    Cow::Borrowed(fonts)
}

/// `/Pattern cs /Name scn`, or for a pattern that needs an underlying color
/// `/PdfPatternRgb cs r g b /Name scn`. `space_op` and `color_op` are the stroke or fill pair.
fn pattern_color_ops(
    space_op: &str,
    color_op: &str,
    id: &crate::PatternId,
    color: Option<&Color>,
    warnings: &mut Vec<PdfWarnMsg>,
) -> Vec<LoOp> {
    let mut operands: Vec<lopdf::Object> = Vec::new();
    let space = match color {
        None => "Pattern",
        Some(color) => {
            if color.is_out_of_range() {
                warnings.push(PdfWarnMsg::error(
                    0,
                    0,
                    format!("PDF color {color:?} is out of range, must be normalized to 0.0 - 1.0"),
                ));
            }
            operands.extend(color.into_vec().into_iter().map(Object::from));
            pattern::pattern_space(color).0
        }
    };
    operands.push(Name(id.0.as_bytes().to_vec()));
    vec![
        LoOp::new(space_op, vec![Name(space.as_bytes().to_vec())]),
        LoOp::new(color_op, operands),
    ]
}

/// The `/ExtGState` dictionary of a resource scope.
fn extgstate_dict(resources: &PdfResources) -> LoDictionary {
    let mut dict = LoDictionary::new();
    for (k, v) in resources.extgstates.map.iter() {
        dict.set(k.0.clone(), crate::graphics::extgstate_to_dict(v));
    }
    dict
}

/// The `/Shading` dictionary of a resource scope.
fn shading_dict(resources: &PdfResources) -> LoDictionary {
    let mut dict = LoDictionary::new();
    for (k, v) in resources.shadings.map.iter() {
        dict.set(k.0.clone(), v.to_dict());
    }
    dict
}

/// The `/Font` dictionary of a resource scope: the embedded fonts, written as objects of `doc`,
/// and the standard fonts that the scope's content streams select.
fn write_font_dict(
    doc: &mut lopdf::Document,
    subset_fonts: &BTreeMap<FontId, RuntimeSubsetInfo>,
    builtin_fonts: BTreeSet<BuiltinFont>,
    must_embed_fonts: bool,
    warnings: &mut Vec<PdfWarnMsg>,
) -> LoDictionary {
    let mut font_dict = LoDictionary::new();
    for (font_id, subset_info) in subset_fonts.iter() {
        let dict = add_subset_font_to_pdf(doc, font_id, subset_info);
        let dict_id = doc.add_object(dict);
        font_dict.set(font_id.0.clone(), Reference(dict_id));
    }

    for internal_font in builtin_fonts {
        // A font of the document with the resource name of the standard font (F1..F14) replaces
        // it: the text is written with that font (see `PdfDocument::replace_builtin_font`).
        // `resolve_current_font` applies the same rule per op.
        if font_dict.has(internal_font.get_pdf_id().as_bytes()) {
            continue;
        }
        if must_embed_fonts {
            warnings.push(PdfWarnMsg::warning(
                0,
                0,
                format!(
                    "standard font {} is not embedded: printpdf has no font program for the 14 \
                     standard fonts, only their metrics, and the conformance standard requires \
                     every font to be embedded. Embed a font with \
                     PdfDocument::replace_builtin_font, turn on the feature include_base_fonts, \
                     or use a font of your own.",
                    internal_font.get_id()
                ),
            ));
        }
        let dict_id = doc.add_object(builtin_font_to_dict(&internal_font));
        font_dict.set(internal_font.get_pdf_id(), Reference(dict_id));
    }
    font_dict
}

fn builtin_font_to_dict(font: &BuiltinFont) -> LoDictionary {
    LoDictionary::from_iter(vec![
        ("Type", Name("Font".into())),
        ("Subtype", Name("Type1".into())),
        ("BaseFont", Name(font.get_id().into())),
        ("Encoding", Name("WinAnsiEncoding".into())),
    ])
}

/// A run of absolutely-positioned glyphs being coalesced into a single `Tm` +
/// kerned `TJ` (see the merger in [`translate_operations`]). `pen` is where the
/// viewer's pen will be after the ops emitted so far, relative to the run
/// origin, in thousandths of an em — advanced by the same `/W` integers
/// ([`get_scaled_glyph_width`]) the viewer applies, so emitted kerns reproduce
/// the absolute glyph positions exactly.
struct PendingGlyphRun {
    matrix: [f32; 6],
    font_res: String,
    font_size: f32,
    pen: f64,
    array: Vec<lopdf::Object>,
}

/// The font of a merged glyph run.
#[derive(Clone, Copy)]
enum RunFont<'a> {
    /// An embedded font: two-byte codes, advanced by the `/W` widths.
    Embedded(&'a RuntimeFontInfo),
    /// A standard font: one-byte codes, advanced by the widths of its metrics.
    Standard(BuiltinFont),
}

fn flush_glyph_run(run: &mut Option<PendingGlyphRun>, content: &mut Vec<LoOp>) {
    if let Some(r) = run.take() {
        content.push(LoOp::new("Tm", r.matrix.iter().copied().map(Object::from).collect()));
        content.push(LoOp::new("TJ", vec![Array(r.array)]));
    }
}

fn flush_pending_tm(tm: &mut Option<[f32; 6]>, content: &mut Vec<LoOp>) {
    if let Some(m) = tm.take() {
        content.push(LoOp::new("Tm", m.iter().copied().map(Object::from).collect()));
    }
}

pub(crate) fn translate_operations(
    ops: &[Op],
    font_infos: &BTreeMap<FontId, RuntimeFontInfo>,
    xobjects: &BTreeMap<XObjectId, XObject>,
    secure: bool,
    warnings: &mut Vec<PdfWarnMsg>,
) -> Vec<u8> {
    let mut content = Vec::new();

    let mut current_font_resource: Option<String> = None;
    // The standard font that the last `SetFont` selected. Its glyph ids are one-byte codes, also
    // when a font of the document replaces it (see `glyph_in_font`).
    let mut current_builtin: Option<BuiltinFont> = None;
    let mut current_font_size: f32 = 0.0;
    // Text state that changes the viewer's pen arithmetic — the glyph-run
    // merger below only runs at the PDF defaults (Tc 0, Tz 100).
    let mut current_char_spacing: f32 = 0.0;
    let mut current_horiz_scaling: f32 = 100.0;

    // Glyph-run merger. Layout code positions every glyph absolutely, as repeating
    // `SetTextMatrix(1 0 0 1 x y)` + `ShowText[GlyphIds]` pairs. Written literally, PDFium's text
    // page puts every character of a line into the first glyph's box, so a selection shows as a
    // sliver at the line start. Each same-baseline sequence is merged into one `Tm` + one `TJ`
    // whose kerns reproduce the same pen positions: the viewer advances by the `/W` width after
    // each glyph, and the kerns are computed against that same integer
    // (`get_scaled_glyph_width`). Anything that breaks the pattern (new baseline, font change,
    // Tc/Tz state, any other op) flushes the run and falls back to literal output.
    let mut pending_tm: Option<[f32; 6]> = None;
    let mut glyph_run: Option<PendingGlyphRun> = None;

    // Text-showing operators are only valid between BT and ET. Written outside, most viewers
    // drop the text without an error (a blank PDF). The ops are still written, but warned about.
    let mut in_text_section = false;
    let mut warned_outside_text_section = false;
    let warn_outside = |op_idx: usize,
                            op_name: &str,
                            warned: &mut bool,
                            warnings: &mut Vec<PdfWarnMsg>| {
        if !*warned {
            warnings.push(PdfWarnMsg::error(
                0,
                op_idx,
                format!(
                    "{op_name} outside of a text section: most PDF viewers will not \
                     display this text. Wrap text operations in \
                     Op::StartTextSection .. Op::EndTextSection (reported once per \
                     content stream)"
                ),
            ));
            *warned = true;
        }
    };

    for (op_idx, op) in ops.iter().enumerate() {
        let consumed = 'merge: {
            match op {
                Op::SetTextMatrix { matrix } if in_text_section => {
                    let m = matrix.as_array();
                    if !(m[0] == 1.0 && m[1] == 0.0 && m[2] == 0.0 && m[3] == 1.0) {
                        break 'merge false;
                    }
                    // Hold the translation — the next ShowText decides whether
                    // it extends the open run or anchors a new one. A held Tm
                    // that nothing consumed is passed through on flush.
                    flush_pending_tm(&mut pending_tm, &mut content);
                    pending_tm = Some(m);
                    true
                }
                Op::ShowText { items }
                    if in_text_section && (pending_tm.is_some() || glyph_run.is_some()) =>
                {
                    let run_font = match resolve_current_font(&current_font_resource, font_infos) {
                        (_, Some(fi)) => RunFont::Embedded(fi),
                        (Some(builtin), None) => RunFont::Standard(builtin),
                        (None, None) => break 'merge false,
                    };
                    let fs = current_font_size;
                    let glyphs_only = !items.is_empty()
                        && items
                            .iter()
                            .all(|i| matches!(i, TextItem::GlyphIds(_) | TextItem::Offset(_)));
                    if !glyphs_only
                        || fs <= 0.0
                        || current_char_spacing != 0.0
                        || current_horiz_scaling != 100.0
                    {
                        break 'merge false;
                    }
                    let font_res = current_font_resource.clone().unwrap_or_default();

                    match pending_tm.take() {
                        Some(m) => {
                            let extending = glyph_run.as_mut().filter(|r| {
                                r.matrix[5] == m[5]
                                    && r.font_res == font_res
                                    && r.font_size == fs
                            });
                            if let Some(r) = extending {
                                // Same baseline: a kern number moves the pen from
                                // wherever the previous glyph left it to this op's
                                // absolute x (TJ numbers translate by -n/1000 em).
                                let dx_em = (m[4] as f64 - r.matrix[4] as f64) * 1000.0
                                    / fs as f64;
                                // Whole thousandths of an em: the layout's positions and
                                // the integer /W widths differ by fractions of a unit per
                                // glyph, invisible but costly as a kern after every glyph.
                                // `pen` keeps the exact position, so the error stays below
                                // half a unit instead of adding up along the line.
                                let kern = (r.pen - dx_em).round();
                                if kern != 0.0 {
                                    r.array.push(Integer(kern as i64));
                                    r.pen -= kern;
                                }
                            } else {
                                flush_glyph_run(&mut glyph_run, &mut content);
                                glyph_run = Some(PendingGlyphRun {
                                    matrix: m,
                                    font_res,
                                    font_size: fs,
                                    pen: 0.0,
                                    array: Vec::new(),
                                });
                            }
                        }
                        None => {
                            // ShowText with no Tm in between continues at the
                            // natural pen position — only safe if the text state
                            // is still the run's.
                            let compatible = glyph_run
                                .as_ref()
                                .is_some_and(|r| r.font_res == font_res && r.font_size == fs);
                            if !compatible {
                                break 'merge false;
                            }
                        }
                    }

                    // Set by the match above in every branch that gets here.
                    let Some(r) = glyph_run.as_mut() else {
                        break 'merge false;
                    };
                    for item in items {
                        match item {
                            TextItem::Offset(o) => {
                                r.array.push(Object::from(*o));
                                r.pen -= *o as f64;
                            }
                            TextItem::GlyphIds(glyphs) => {
                                for cp in glyphs {
                                    // The code of the glyph and its width in 1/1000 em: the `/W`
                                    // width of an embedded font, the metrics width of a
                                    // standard font, which is what the viewer advances by.
                                    let (code, width) = match run_font {
                                        RunFont::Embedded(fi) => {
                                            let gid = glyph_in_font(cp.gid, current_builtin, fi);
                                            (
                                                remap_gid(Some(fi), gid).to_be_bytes().to_vec(),
                                                get_scaled_glyph_width(&fi.parsed_font, gid),
                                            )
                                        }
                                        RunFont::Standard(builtin) => {
                                            let code = builtin.code_of_glyph(cp.gid);
                                            (
                                                vec![code],
                                                i64::from(builtin.code_width(code).unwrap_or(0)),
                                            )
                                        }
                                    };
                                    // glyphs with no kern between them share one string
                                    match r.array.last_mut() {
                                        Some(LoString(bytes, Hexadecimal)) => bytes.extend_from_slice(&code),
                                        _ => r.array.push(LoString(code, Hexadecimal)),
                                    }
                                    r.pen += width as f64;
                                    if cp.offset != 0.0 {
                                        r.array.push(Object::from(cp.offset));
                                        r.pen -= cp.offset as f64;
                                    }
                                }
                            }
                            // `glyphs_only` excluded text items above.
                            TextItem::Text(_) => {}
                        }
                    }
                    true
                }
                _ => false,
            }
        };
        if !consumed {
            // Any other op interrupts the pattern: emit what's pending, in
            // stream order, before the op itself is serialized below.
            flush_glyph_run(&mut glyph_run, &mut content);
            flush_pending_tm(&mut pending_tm, &mut content);
        } else {
            continue;
        }
        match op {
            Op::SetRenderingIntent { intent } => {
                content.push(LoOp::new("ri", vec![Name(intent.get_id().into())]));
            }
            Op::SetColorSpaceFill { id } => {
                content.push(LoOp::new("cs", vec![Name(id.clone().into())]));
            }
            Op::SetColorSpaceStroke { id } => {
                content.push(LoOp::new("CS", vec![Name(id.clone().into())]));
            }
            Op::SetHorizontalScaling { percent } => {
                current_horiz_scaling = *percent;
                content.push(LoOp::new("Tz", vec![Object::from(*percent)]));
            }
            Op::AddLineBreak => {
                content.push(LoOp::new("T*", vec![]));
            }
            Op::Marker { id } => {
                content.push(LoOp::new("MP", vec![Name(id.clone().into())]));
            }
            Op::BeginLayer { layer_id } => {
                content.push(LoOp::new(
                    "BDC",
                    vec![Name("OC".into()), Name(layer_id.0.clone().into())],
                ));
            }
            Op::EndLayer => {
                content.push(LoOp::new("EMC", vec![]));
            }
            Op::SaveGraphicsState => {
                content.push(LoOp::new("q", vec![]));
            }
            Op::RestoreGraphicsState => {
                content.push(LoOp::new("Q", vec![]));
            }
            Op::LoadGraphicsState { gs } => {
                content.push(LoOp::new("gs", vec![Name(gs.0.as_bytes().to_vec())]));
            }
            Op::SetFillPattern { id, color } => {
                content.append(&mut pattern_color_ops("cs", "scn", id, color.as_ref(), warnings));
            }
            Op::SetOutlinePattern { id, color } => {
                content.append(&mut pattern_color_ops("CS", "SCN", id, color.as_ref(), warnings));
            }
            Op::PaintShading { id } => {
                // `sh` paints the named shading over the current clip region.
                content.push(LoOp::new("sh", vec![Name(id.0.as_bytes().to_vec())]));
            }
            Op::StartTextSection => {
                in_text_section = true;
                content.push(LoOp::new("BT", vec![]));
            }
            Op::EndTextSection => {
                in_text_section = false;
                content.push(LoOp::new("ET", vec![]));
            }
            Op::SetFont { font, size } => {
                let font_resource_name = font.get_resource_name();
                current_font_resource = Some(font_resource_name.clone());
                current_builtin = match font {
                    crate::ops::PdfFontHandle::Builtin(builtin) => Some(*builtin),
                    crate::ops::PdfFontHandle::External(_) => None,
                };
                current_font_size = size.0;
                content.push(LoOp::new(
                    "Tf",
                    vec![lopdf::Object::Name(font_resource_name.as_bytes().to_vec()), size.0.into()],
                ));
            }
            Op::ShowText { items } => {
                if !in_text_section {
                    warn_outside(op_idx, "Op::ShowText", &mut warned_outside_text_section, warnings);
                }
                // ShowText maps to Tj/TJ - font must be set via SetFont first
                let (builtin_font, font_info) =
                    resolve_current_font(&current_font_resource, font_infos);

                encode_text_items_to_pdf(
                    items,
                    font_info,
                    builtin_font.as_ref(),
                    current_builtin,
                    &mut content,
                );
            }
            Op::SetLineHeight { lh } => {
                content.push(LoOp::new("TL", vec![Object::from(lh.0)]));
            }
            Op::SetWordSpacing { pt } => {
                content.push(LoOp::new("Tw", vec![Object::from(pt.0)]));
            }
            Op::SetTextCursor { pos } => {
                content.push(LoOp::new("Td", vec![pos.x.0.into(), pos.y.0.into()]));
            }
            Op::SetFillColor { col } => {
                let ci = match &col {
                    Color::Rgb(_) => "rg",
                    Color::Cmyk(_) | Color::SpotColor(_) => "k",
                    Color::Greyscale(_) => "g",
                };

                if col.is_out_of_range() {
                    warnings.push(PdfWarnMsg::error(
                        0,
                        0,
                        format!(
                            "PDF color {col:?} is out of range, must be normalized to 0.0 - 1.0"
                        ),
                    ));
                }
                let cvec = col.into_vec().into_iter().map(Object::from).collect();
                content.push(LoOp::new(ci, cvec));
            }
            Op::SetOutlineColor { col } => {
                let ci = match &col {
                    Color::Rgb(_) => "RG",
                    Color::Cmyk(_) | Color::SpotColor(_) => "K",
                    Color::Greyscale(_) => "G",
                };
                if col.is_out_of_range() {
                    warnings.push(PdfWarnMsg::error(
                        0,
                        0,
                        format!(
                            "PDF color {col:?} is out of range, must be normalized to 0.0 - 1.0"
                        ),
                    ));
                }
                let cvec = col.into_vec().into_iter().map(Object::from).collect();
                content.push(LoOp::new(ci, cvec));
            }
            Op::SetOutlineThickness { pt } => {
                content.push(LoOp::new("w", vec![Object::from(pt.0)]));
            }
            Op::SetLineDashPattern { dash } => {
                let dash_array_floats = dash.pattern.iter().copied().map(Object::from).collect();
                content.push(LoOp::new(
                    "d",
                    vec![Array(dash_array_floats), Object::from(dash.offset)],
                ));
            }
            Op::SetLineJoinStyle { join } => {
                content.push(LoOp::new("j", vec![Integer(join.id())]));
            }
            Op::SetMiterLimit { limit } => {
                content.push(LoOp::new("M", vec![Object::from(limit.0)]));
            }
            Op::SetLineCapStyle { cap } => {
                content.push(LoOp::new("J", vec![Integer(cap.id())]));
            }
            Op::SetTextRenderingMode { mode } => {
                content.push(LoOp::new("Tr", vec![Integer(mode.id())]));
            }
            Op::SetCharacterSpacing { multiplier } => {
                current_char_spacing = *multiplier;
                content.push(LoOp::new("Tc", vec![Object::from(*multiplier)]));
            }
            Op::SetLineOffset { multiplier } => {
                content.push(LoOp::new("Ts", vec![Object::from(*multiplier)]));
            }
            Op::DrawLine { line } => {
                content.append(&mut line_to_stream_ops(line));
            }
            Op::DrawPolygon { polygon } => {
                content.append(&mut polygon_to_stream_ops(polygon));
            }
            Op::DrawRectangle { rectangle } => {
                content.append(&mut rectangle_to_stream_ops(rectangle));
            }
            Op::SetTransformationMatrix { matrix } => {
                content.push(LoOp::new(
                    "cm",
                    matrix.as_array().iter().copied().map(Object::from).collect(),
                ));
            }
            Op::SetTextMatrix { matrix } => {
                content.push(LoOp::new(
                    "Tm",
                    matrix.as_array().iter().copied().map(Object::from).collect(),
                ));
            }
            Op::LinkAnnotation { link: _ } => {}
            Op::UseXobject { id, transform } => {
                use crate::matrix::CurTransMat;
                let mut t = CurTransMat::Identity;
                // `no_auto_scale`: parsed content already carries its placement
                // in its own matrix ops — suppress the unit-square → pixel-size
                // convenience scale instead of forcing callers to cancel it.
                let wh = if transform.no_auto_scale {
                    None
                } else {
                    xobjects.get(id).and_then(|xobj| xobj.get_width_height())
                };
                for q in transform.get_ctms(wh) {
                    t = CurTransMat::Raw(CurTransMat::combine_matrix(t.as_array(), q.as_array()));
                }

                content.push(LoOp::new("q", vec![]));
                content.push(LoOp::new(
                    "cm",
                    t.as_array().into_iter().map(Object::from).collect(),
                ));
                content.push(LoOp::new("Do", vec![Name(id.0.as_bytes().to_vec())]));
                content.push(LoOp::new("Q", vec![]));
            }
            Op::BeginInlineImage => {
                content.push(LoOp::new("BI", vec![]));
            }
            Op::BeginInlineImageData => {
                content.push(LoOp::new("ID", vec![]));
            }
            Op::EndInlineImage => {
                content.push(LoOp::new("EI", vec![]));
            }
            Op::BeginMarkedContent { tag } => {
                content.push(LoOp::new("BMC", vec![Name(tag.clone().into())]));
            }
            Op::BeginMarkedContentWithProperties { tag, properties } => {
                content.push(LoOp::new(
                    "BDC",
                    vec![Name(tag.clone().into()), properties.to_lopdf()]
                ));
            }
            Op::BeginOptionalContent { layer_id } => {
                content.push(LoOp::new(
                    "BDC",
                    vec![Name("OC".into()), Name(layer_id.0.clone().into())],
                ));
            }
            Op::DefineMarkedContentPoint { tag, properties } => {
                let props = Array(properties.iter().map(|item| item.to_lopdf()).collect());
                content.push(LoOp::new("DP", vec![Name(tag.clone().into()), props]));
            }
            Op::EndMarkedContent | Op::EndMarkedContentWithProperties | Op::EndOptionalContent => {
                content.push(LoOp::new("EMC", vec![]));
            }
            Op::BeginCompatibilitySection => {
                content.push(LoOp::new("BX", vec![]));
            }
            Op::EndCompatibilitySection => {
                content.push(LoOp::new("EX", vec![]));
            }
            // `'` and `"` show text like `Tj`, so they need the same encoding as the selected
            // font: glyph ids for an external font, WinAnsi for a built-in one.
            Op::MoveToNextLineShowText { text } => {
                if !in_text_section {
                    warn_outside(
                        op_idx,
                        "Op::MoveToNextLineShowText",
                        &mut warned_outside_text_section,
                        warnings,
                    );
                }
                let (builtin_font, font_info) =
                    resolve_current_font(&current_font_resource, font_infos);
                content.push(LoOp::new(
                    "'",
                    vec![encode_text_for_font(text, font_info, builtin_font.as_ref())],
                ));
            }
            Op::SetSpacingMoveAndShowText {
                word_spacing,
                char_spacing,
                text,
            } => {
                if !in_text_section {
                    warn_outside(
                        op_idx,
                        "Op::SetSpacingMoveAndShowText",
                        &mut warned_outside_text_section,
                        warnings,
                    );
                }
                let (builtin_font, font_info) =
                    resolve_current_font(&current_font_resource, font_infos);
                // The `"` operator assigns Tw and Tc as a side effect.
                current_char_spacing = *char_spacing;
                content.push(LoOp::new(
                    "\"",
                    vec![
                        Object::from(*word_spacing),
                        Object::from(*char_spacing),
                        encode_text_for_font(text, font_info, builtin_font.as_ref()),
                    ],
                ));
            }
            Op::MoveTextCursorAndSetLeading { tx, ty } => {
                content.push(LoOp::new("TD", vec![Object::from(*tx), Object::from(*ty)]));
            }
            // A tagged document has these replaced by marked content before (see
            // `structure::mark_page`); without a structure tree the elements are left out.
            Op::BeginStructElement { .. } | Op::EndStructElement => {}
            Op::BeginArtifact => {
                content.push(LoOp::new("BMC", vec![Name("Artifact".into())]));
            }
            Op::EndArtifact => {
                content.push(LoOp::new("EMC", vec![]));
            }
            Op::Unknown { key, value } => {
                // `Op::Unknown` is written only when `secure` is off.
                if !secure {
                    content.push(LoOp::new(
                        key.as_str(),
                        value.iter().map(|s| s.to_lopdf()).collect(),
                    ));
                }
            }
        }
    }

    flush_glyph_run(&mut glyph_run, &mut content);
    flush_pending_tm(&mut pending_tm, &mut content);

    lopdf::content::Content {
        operations: content,
    }
    .encode()
    .unwrap_or_default()
}

/// Resolve the font selected by the most recent `Tf` into either a built-in face or an
/// embedded one. Every text-showing operator (`Tj`, `TJ`, `'`, `"`) needs this, because
/// the two classes encode their strings completely differently.
fn resolve_current_font<'a>(
    current_font_resource: &Option<String>,
    font_infos: &'a BTreeMap<FontId, RuntimeFontInfo>,
) -> (Option<BuiltinFont>, Option<&'a RuntimeFontInfo>) {
    // The document's own fonts win: a parsed PDF often names embedded fonts F1..F14, and
    // treating those as standard fonts would WinAnsi-encode text that belongs to a Type0 font.
    // Standard-font naming applies only when no embedded font has the name (the parser uses the
    // same rule).
    let info = current_font_resource
        .as_ref()
        .and_then(|r| font_infos.get(&FontId(r.clone())));

    let builtin = if info.is_none() {
        current_font_resource
            .as_ref()
            .and_then(|r| BuiltinFont::from_id(r))
    } else {
        None
    };

    (builtin, info)
}

/// The glyph of the embedded font `font_info` that a text op shows for glyph id `gid`.
///
/// Glyph ids of text set in a standard font (`builtin`, the font of the `SetFont`) are the
/// one-byte codes of its metrics face ([`BuiltinFont::get_parsed_font`]). When a font of the
/// document replaces the standard font ([`crate::PdfDocument::replace_builtin_font`]), the glyph
/// is looked up in that font by the character of the code. Other glyph ids are the font's own.
fn glyph_in_font(gid: u16, builtin: Option<BuiltinFont>, font_info: &RuntimeFontInfo) -> u16 {
    replacement_glyph(gid, builtin, &font_info.parsed_font)
}

/// [`glyph_in_font`] for the face itself.
fn replacement_glyph(gid: u16, builtin: Option<BuiltinFont>, font: &ParsedFont) -> u16 {
    match builtin {
        Some(builtin) => font
            .lookup_glyph_index(u32::from(builtin.char_of_glyph(gid)))
            .unwrap_or(0),
        None => gid,
    }
}

/// Map an original glyph id to the subset's renumbered id when the font was
/// subset; otherwise return it unchanged. Unmapped gids fall back to 0 (.notdef).
fn remap_gid(font_info: Option<&RuntimeFontInfo>, gid: u16) -> u16 {
    match font_info.and_then(|fi| fi.gid_remap.as_ref()) {
        Some(map) => map.get(&gid).copied().unwrap_or(0),
        None => gid,
    }
}

/// Writes `items` as one `Tj` (a single plain string) or `TJ` (anything else) operator.
///
/// `font_info` is the embedded font the text is written with, `builtin_font` the standard font
/// when there is none, and `selected_builtin` the standard font that `SetFont` selected (also when
/// an embedded font replaces it).
fn encode_text_items_to_pdf(
    items: &[TextItem],
    font_info: Option<&RuntimeFontInfo>,
    builtin_font: Option<&BuiltinFont>,
    selected_builtin: Option<BuiltinFont>,
    content: &mut Vec<LoOp>,
) {
    if items.is_empty() {
        return;
    }

    let mut tj_array = Vec::new();

    for item in items {
        match item {
            TextItem::Text(text) => {
                tj_array.push(encode_text_for_font(text, font_info, builtin_font));
            }
            TextItem::Offset(offset) => {
                tj_array.push(Object::from(*offset));
            }
            TextItem::GlyphIds(glyphs) => {
                // Glyph ids go through `gid_remap` when the font is subset. A standard font shows
                // one-byte codes, which are the glyph ids of its metrics face.
                for codepoint in glyphs {
                    let bytes = match (font_info, builtin_font) {
                        (Some(fi), _) => {
                            let gid = glyph_in_font(codepoint.gid, selected_builtin, fi);
                            remap_gid(Some(fi), gid).to_be_bytes().to_vec()
                        }
                        (None, Some(builtin)) => vec![builtin.code_of_glyph(codepoint.gid)],
                        (None, None) => codepoint.gid.to_be_bytes().to_vec(),
                    };
                    tj_array.push(LoString(bytes, Hexadecimal));
                    if codepoint.offset != 0.0 {
                        tj_array.push(Object::from(codepoint.offset));
                    }
                }
            }
        }
    }

    if tj_array.len() == 1 && !items.iter().any(|i| matches!(i, TextItem::Offset(_) | TextItem::GlyphIds(_))) {
        // Single text item with no kerning - use simpler Tj
        content.push(LoOp::new("Tj", vec![tj_array.swap_remove(0)]));
    } else {
        // Multiple items or has kerning offsets - use TJ
        content.push(LoOp::new("TJ", vec![Array(tj_array)]));
    }
}

fn needs_hex_encoding(bytes: &[u8]) -> bool {
    bytes.iter().any(|&b| {
        // Bytes that require hex encoding:
        // - Control characters
        // - Non-ASCII characters
        // - Special characters like (, ), \, etc.
        !(32..=126).contains(&b) || b == b'(' || b == b')' || b == b'\\' || b == b'%'
    })
}

/// Encodes `text` as `WinAnsiEncoding` bytes (ISO 32000-1, Annex D.2; effectively CP1252).
///
/// The 14 built-in fonts are written with `/Encoding /WinAnsiEncoding`, a single-byte encoding, so
/// their text must be WinAnsi bytes. UTF-8 would show `ü` (`C3 BC`) as the two characters `Ã¼`
/// and the text could not be copied. The table lives here so that the result does not depend on
/// what lopdf's own text encoding supports.
///
/// Characters WinAnsi cannot represent become `?`.
fn encode_win_ansi(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| crate::text::win_ansi_byte(c).unwrap_or(b'?'))
        .collect()
}

/// Encode a run of text for whichever font is currently selected.
///
/// The two font classes have completely different byte-level contracts, and getting them
/// crossed is silent — the page still renders, it just renders the wrong thing:
///
/// - **External fonts** are Identity-H CID fonts, so the string is a sequence of
///   big-endian `u16` glyph ids (renumbered when the font was subset).
/// - **Built-in fonts** are `/WinAnsiEncoding`, so the string is single-byte WinAnsi.
fn encode_text_for_font(
    text: &str,
    font_info: Option<&RuntimeFontInfo>,
    builtin_font: Option<&BuiltinFont>,
) -> lopdf::Object {
    if let Some(font_info) = font_info {
        let bytes: Vec<u8> = text
            .chars()
            .flat_map(|c| {
                let orig = font_info.parsed_font.lookup_glyph_index(c as u32).unwrap_or(0);
                remap_gid(Some(font_info), orig).to_be_bytes()
            })
            .collect();
        // CID strings are always hex — a raw glyph id byte pair is not printable text.
        return LoString(bytes, Hexadecimal);
    }

    // No external font selected: the 14 standard fonts (and the "no font set" fallback)
    // are all WinAnsi.
    let _ = builtin_font;
    let bytes = encode_win_ansi(text);
    let format = if needs_hex_encoding(&bytes) {
        Hexadecimal
    } else {
        Literal
    };
    LoString(bytes, format)
}

/// Runtime font information for text encoding
/// This is used during PDF serialization to look up glyph IDs
#[derive(Debug, Clone)]
pub(crate) struct RuntimeFontInfo {
    pub parsed_font: ParsedFont,
    /// When the font is subset, maps each original glyph id -> the renumbered
    /// subset glyph id. The content stream must emit the subset ids so they line
    /// up with the renumbered font program, its `/W` widths and `/ToUnicode`
    /// (all keyed by the new ids). `None` when the full font is embedded — then
    /// the content keeps original gids (which match the un-renumbered font).
    pub gid_remap: Option<BTreeMap<u16, u16>>,
}

/// Font subsetting information computed at serialization time (when subsetting is enabled)
#[derive(Debug, Clone)]
pub(crate) struct RuntimeSubsetInfo {
    pub original_font: ParsedFont,
    pub subset_font_bytes: Vec<u8>,
    pub cid_to_unicode_map: String,
    pub widths_list: Vec<lopdf::Object>,
    pub ascent: i64,
    pub descent: i64,
    /// Original glyph id -> the Identity-H code the content stream must emit.
    ///
    /// That code is the renumbered subset glyph id when the font was subset and, for CID-keyed
    /// CFF fonts, the CID that the embedded font's charset assigns to the glyph (viewers resolve
    /// codes through that charset). Empty when codes stay the original glyph ids (full TTF or
    /// name-keyed CFF embed).
    pub gid_remap: BTreeMap<u16, u16>,
    /// Whether the embedded font program was actually subset (renumbered). Controls
    /// the `XXXXXX+` subset tag on /BaseFont and /FontName — a full embed must not
    /// carry one.
    pub was_subset: bool,
}

/// Collects the glyphs that each font uses in the content streams (glyph id to its text), for
/// subsetting and for the ToUnicode CMaps. A content stream is the ops of a page or of a form.
fn collect_used_glyphs(
    streams: &[&[Op]],
    fonts: &BTreeMap<FontId, crate::font::PdfFont>,
) -> BTreeMap<FontId, BTreeMap<u16, String>> {
    let mut used_glyphs: BTreeMap<FontId, BTreeMap<u16, String>> = BTreeMap::new();
    
    for ops in streams {
        let mut current_font_id: Option<FontId> = None;
        // The standard font that `SetFont` selected: its glyph ids are one-byte codes.
        let mut current_builtin: Option<BuiltinFont> = None;
        
        for op in ops.iter() {
            match op {
                Op::SetFont { font, .. } => {
                    // Track the current font for subsequent text operations
                    match font {
                        crate::ops::PdfFontHandle::External(font_id) => {
                            current_font_id = Some(font_id.clone());
                            current_builtin = None;
                        }
                        // A standard font is not embedded. A font of the document with its
                        // resource name replaces it (`PdfDocument::replace_builtin_font`) and
                        // is subset to the glyphs of the text set in the standard font.
                        crate::ops::PdfFontHandle::Builtin(builtin) => {
                            current_font_id = Some(FontId(builtin.get_pdf_id().to_string()));
                            current_builtin = Some(*builtin);
                        }
                    }
                }
                Op::ShowText { items } => {
                    if let Some(ref font_id) = current_font_id {
                        if let Some(pdf_font) = fonts.get(font_id) {
                            let font_glyphs = used_glyphs.entry(font_id.clone()).or_default();
                            
                            for item in items {
                                match item {
                                    TextItem::Text(text) => {
                                        // Convert each character to glyph ID using the font
                                        for c in text.chars() {
                                            if let Some(glyph_id) = pdf_font.parsed_font.lookup_glyph_index(c as u32) {
                                                font_glyphs.insert(glyph_id, c.to_string());
                                            }
                                        }
                                    }
                                    TextItem::GlyphIds(glyphs) => {
                                        // Direct glyph IDs - get the unicode codepoint from CID
                                        for codepoint in glyphs {
                                            let gid = replacement_glyph(
                                                codepoint.gid,
                                                current_builtin,
                                                &pdf_font.parsed_font,
                                            );
                                            let character = if let Some(ref cid) = codepoint.cid {
                                                // The full text of the glyph (several chars for a
                                                // ligature such as "fi") keeps copy-paste working in
                                                // the regenerated ToUnicode CMap.
                                                cid.clone()
                                            } else {
                                                // Try reverse lookup from the font's cache
                                                pdf_font.parsed_font.get_glyph_primary_char(gid)
                                                    .map(|c| c.to_string())
                                                    .unwrap_or_else(|| "\u{FFFD}".to_string())
                                            };
                                            // Always record the glyph, even when the reverse char
                                            // lookup failed: otherwise the glyph is dropped from the
                                            // map and the font is never embedded. The fallback char
                                            // ('\u{FFFD}') only affects the ToUnicode mapping. An
                                            // empty text (a glyph in a cluster whose text another
                                            // glyph carries) never replaces the text a glyph was
                                            // shown with.
                                            if !character.is_empty() || !font_glyphs.contains_key(&gid) {
                                                font_glyphs.insert(gid, character);
                                            }
                                        }
                                    }
                                    TextItem::Offset(_) => {
                                        // Offsets don't contribute glyphs
                                    }
                                }
                            }
                        }
                    }
                }
                // `'` and `"` show text like `Tj`; a font used only through them must still be
                // embedded.
                Op::MoveToNextLineShowText { text }
                | Op::SetSpacingMoveAndShowText { text, .. } => {
                    if let Some(ref font_id) = current_font_id {
                        if let Some(pdf_font) = fonts.get(font_id) {
                            let font_glyphs = used_glyphs
                                .entry(font_id.clone())
                                .or_default();

                            for c in text.chars() {
                                if let Some(glyph_id) =
                                    pdf_font.parsed_font.lookup_glyph_index(c as u32)
                                {
                                    font_glyphs.insert(glyph_id, c.to_string());
                                }
                            }
                        }
                    }
                }
                _ => {
                    // Other operations don't affect glyph usage
                }
            }
        }
    }

    used_glyphs
}

const DEFAULT_CHARACTER_WIDTH: i64 = 1000;

fn line_to_stream_ops(line: &Line) -> Vec<LoOp> {
    /// Move to point
    pub const OP_PATH_CONST_MOVE_TO: &str = "m";
    /// Straight line to point
    pub const OP_PATH_CONST_LINE_TO: &str = "l";
    /// Cubic bezier with three control points
    pub const OP_PATH_CONST_4BEZIER: &str = "c";
    /// Stroke path
    pub const OP_PATH_PAINT_STROKE: &str = "S";
    /// Close path
    pub const OP_PATH_CLOSE: &str = "h";

    let mut operations = Vec::new();

    let Some((first, mut rest)) = line.points.split_first() else {
        return operations;
    };

    // Start with a move to the first point
    operations.push(LoOp::new(
        OP_PATH_CONST_MOVE_TO,
        vec![first.p.x.into(), first.p.y.into()],
    ));

    // Process remaining points
    while let Some((current, tail)) = rest.split_first() {
        match tail {
            // A bezier handle followed by a second handle and an end point is a cubic curve
            [control2, end_point, after @ ..] if current.bezier && control2.bezier => {
                operations.push(LoOp::new(
                    OP_PATH_CONST_4BEZIER,
                    vec![
                        current.p.x.into(),
                        current.p.y.into(),
                        control2.p.x.into(),
                        control2.p.y.into(),
                        end_point.p.x.into(),
                        end_point.p.y.into(),
                    ],
                ));
                rest = after;
            }
            // A regular point, or a handle that has no second handle and end point after it:
            // a straight line
            _ => {
                operations.push(LoOp::new(
                    OP_PATH_CONST_LINE_TO,
                    vec![current.p.x.into(), current.p.y.into()],
                ));
                rest = tail;
            }
        }
    }

    // Add final operations
    if line.is_closed {
        // Close the path before stroking
        operations.push(LoOp::new(OP_PATH_CLOSE, vec![]));
        operations.push(LoOp::new(OP_PATH_PAINT_STROKE, vec![]));
    } else {
        // Just stroke without closing
        operations.push(LoOp::new(OP_PATH_PAINT_STROKE, vec![]));
    }

    operations
}

fn polygon_to_stream_ops(poly: &Polygon) -> Vec<LoOp> {
    /// Move to point
    pub const OP_PATH_CONST_MOVE_TO: &str = "m";
    /// Straight line to point
    pub const OP_PATH_CONST_LINE_TO: &str = "l";
    /// Cubic bezier with three control points
    pub const OP_PATH_CONST_4BEZIER: &str = "c";
    /// End path without filling or stroking
    pub const OP_PATH_PAINT_END: &str = "n";

    let mut operations = Vec::new();

    if poly.rings.is_empty() {
        return operations;
    }

    for ring in &poly.rings {
        let Some((first, mut rest)) = ring.points.split_first() else {
            continue;
        };

        // Start with a move to the first point
        operations.push(LoOp::new(
            OP_PATH_CONST_MOVE_TO,
            vec![first.p.x.into(), first.p.y.into()],
        ));

        // Process remaining points
        while let Some((current, tail)) = rest.split_first() {
            match tail {
                // A bezier handle followed by a second handle and an end point is a cubic curve
                [control2, end_point, after @ ..] if current.bezier && control2.bezier => {
                    operations.push(LoOp::new(
                        OP_PATH_CONST_4BEZIER,
                        vec![
                            current.p.x.into(),
                            current.p.y.into(),
                            control2.p.x.into(),
                            control2.p.y.into(),
                            end_point.p.x.into(),
                            end_point.p.y.into(),
                        ],
                    ));
                    rest = after;
                }
                // A regular point, or a handle that has no second handle and end point after
                // it: a straight line
                _ => {
                    operations.push(LoOp::new(
                        OP_PATH_CONST_LINE_TO,
                        vec![current.p.x.into(), current.p.y.into()],
                    ));
                    rest = tail;
                }
            }
        }
    }

    // Explicitly close the path with 'h' before applying painting operations
    operations.push(LoOp::new("h", vec![]));

    // Apply the painting operation based on the mode
    match poly.mode {
        PaintMode::Clip => {
            operations.push(LoOp::new(poly.winding_order.get_clip_op(), vec![]));
            // End the path with 'n' only after clipping
            operations.push(LoOp::new(OP_PATH_PAINT_END, vec![]));
        }
        PaintMode::Fill => {
            operations.push(LoOp::new(poly.winding_order.get_fill_op(), vec![]));
        }
        PaintMode::Stroke => {
            // Use 'S' (stroke) rather than 's' (close and stroke) since we already closed with 'h'
            operations.push(LoOp::new("S", vec![]));
        }
        PaintMode::FillStroke => {
            operations.push(LoOp::new(
                poly.winding_order.get_fill_stroke_close_op(),
                vec![],
            ));
        }
    }

    operations
}

fn rectangle_to_stream_ops(rectangle: &crate::Rect) -> Vec<LoOp> {
    use crate::graphics::{PaintMode, WindingOrder};

    let mut operations = Vec::new();

    // x, y, width, height. `re` appends a complete (closed) rectangle subpath.
    operations.push(LoOp::new(
        "re",
        vec![
            rectangle.x.into(),
            rectangle.y.into(),
            rectangle.width.into(),
            rectangle.height.into()
        ],
    ));

    // Honor the rectangle's paint mode (as `polygon_to_stream_ops` does); `n` alone would paint
    // nothing.
    let winding = rectangle.winding_order.unwrap_or(WindingOrder::NonZero);
    match rectangle.mode {
        Some(PaintMode::Clip) => {
            // Set the rectangle as a clip path, then end the path with `n`.
            operations.push(LoOp::new(winding.get_clip_op(), vec![]));
            operations.push(LoOp::new("n", vec![]));
        }
        Some(PaintMode::Fill) => {
            operations.push(LoOp::new(winding.get_fill_op(), vec![]));
        }
        Some(PaintMode::Stroke) => {
            operations.push(LoOp::new("S", vec![]));
        }
        Some(PaintMode::FillStroke) => {
            operations.push(LoOp::new(winding.get_fill_stroke_op(), vec![]));
        }
        None => {
            // No paint mode: apply any winding_order as a clip and end the path without painting.
            match rectangle.winding_order {
                Some(WindingOrder::NonZero) => operations.push(LoOp::new("W", vec![])),
                Some(WindingOrder::EvenOdd) => operations.push(LoOp::new("W*", vec![])),
                None => {}
            }
            operations.push(LoOp::new("n", vec![]));
        }
    }

    operations
}

/// Prepares the fonts of one resource scope for serialization, for the content streams that name
/// them: the pages (and the forms without resources of their own) for the fonts of the document,
/// the form for the fonts of a form. Returns
/// - font_infos: used by `translate_operations` for glyph ID lookup,
/// - subset_infos: used for font dictionary creation (full fonts or subsetted).
pub(crate) fn prepare_fonts_for_streams(
    fonts: &BTreeMap<FontId, crate::font::PdfFont>,
    streams: &[&[Op]],
    _do_subset: bool,
    warnings: &mut Vec<PdfWarnMsg>,
) -> (BTreeMap<FontId, RuntimeFontInfo>, BTreeMap<FontId, RuntimeSubsetInfo>) {
    let mut font_infos = BTreeMap::new();
    let mut subset_infos = BTreeMap::new();
    
    // First pass: collect used glyphs for each font
    let used_glyphs = collect_used_glyphs(streams, fonts);
    
    // Second pass: create info for each font
    for (font_id, pdf_font) in fonts {
        let glyph_usage = used_glyphs.get(font_id).cloned().unwrap_or_default();
        
        if glyph_usage.is_empty() {
            continue; // Skip unused fonts
        }
        
        // Always create RuntimeFontInfo for text encoding. `gid_remap` is filled
        // below iff this font is actually subset (renumbered).
        font_infos.insert(font_id.clone(), RuntimeFontInfo {
            parsed_font: pdf_font.parsed_font.clone(),
            gid_remap: None,
        });
        
        // Create RuntimeSubsetInfo for font dictionary
        #[cfg(feature = "text_layout")]
        let subset_info = if _do_subset &&
                             pdf_font.meta.requires_subsetting &&
                             pdf_font.meta.embedding_mode == crate::font::FontEmbeddingMode::Subset {
            // Try subsetting, fall back to full font if it fails
            match create_subset_runtime_info(font_id, pdf_font, &glyph_usage, warnings) {
                Some(info) => info,
                None => create_full_font_runtime_info(font_id, pdf_font, &glyph_usage, warnings),
            }
        } else {
            // Use full font without subsetting
            create_full_font_runtime_info(font_id, pdf_font, &glyph_usage, warnings)
        };

        #[cfg(not(feature = "text_layout"))]
        let subset_info = create_full_font_runtime_info(font_id, pdf_font, &glyph_usage, warnings);

        // If the font was actually subset (renumbered), the content stream must
        // emit the subset glyph ids — thread the remap into the text encoder.
        if !subset_info.gid_remap.is_empty() {
            if let Some(fi) = font_infos.get_mut(font_id) {
                fi.gid_remap = Some(subset_info.gid_remap.clone());
            }
        }

        subset_infos.insert(font_id.clone(), subset_info);
    }
    
    (font_infos, subset_infos)
}

/// Create subset info by actually subsetting the font (requires text_layout feature)
#[cfg(feature = "text_layout")]
fn create_subset_runtime_info(
    font_id: &FontId,
    pdf_font: &crate::font::PdfFont,
    glyph_usage: &BTreeMap<u16, String>,
    warnings: &mut Vec<PdfWarnMsg>,
) -> Option<RuntimeSubsetInfo> {
    let subset_result = crate::font::subset_font(&pdf_font.parsed_font, glyph_usage);
    
    match subset_result {
        Ok(subset) => {
            let mut font_warnings = Vec::new();
            if let Some(subset_font) = ParsedFont::from_bytes(&subset.bytes, 0, &mut font_warnings) {

                // The original-to-new gid renumbering comes from `subset.glyph_mapping`, which
                // mirrors the glyph order handed to allsorts (see `crate::font::subset_font`). It
                // must not be recovered from the subset font's cmap: shaper-produced glyphs have
                // no usable char-to-gid entry (a ligature "fi" would resolve to the plain 'f'
                // outline), and glyphs whose codepoint maps to a different default glyph would
                // become .notdef.
                // The Identity-H code for each glyph: the subset gid itself for glyf and name-keyed
                // CFF outlines, but the subset charset's CID for CID-keyed CFF, because the allsorts
                // subsetter keeps the original font's CIDs and spec-following viewers (Acrobat,
                // Preview) resolve codes through that charset. Content stream, /W and /ToUnicode
                // are all keyed by these codes.
                let subset_gid_to_code =
                    crate::font::cff_charset_gid_to_cid_map(&subset.bytes, 0);

                let mut gid_remap: BTreeMap<u16, u16> = BTreeMap::new();
                let mut coded_glyphs: Vec<(u16, u16, String)> = Vec::new();
                for (orig_gid, (new_gid, ch)) in subset.glyph_mapping.iter() {
                    let code = subset_gid_to_code
                        .as_ref()
                        .and_then(|m| m.get(new_gid).copied())
                        .unwrap_or(*new_gid);
                    gid_remap.insert(*orig_gid, code);
                    coded_glyphs.push((code, *new_gid, ch.clone()));
                }
                // The /W run-length groups and ToUnicode bfranges need ascending codes.
                // Subset gids ascend with original gids, but charset CIDs need not.
                coded_glyphs.sort_by_key(|a| a.0);

                let coded_unicode: Vec<(u16, String)> = coded_glyphs
                    .iter()
                    .map(|(code, _, ch)| (*code, ch.clone()))
                    .collect();
                let cid_to_unicode_map = crate::font::generate_cmap_string(
                    &subset_font,
                    font_id,
                    &coded_unicode
                );

                let width_entries: Vec<(u16, u16)> = coded_glyphs
                    .iter()
                    .map(|(code, new_gid, _)| (*code, *new_gid))
                    .collect();
                let widths =
                    crate::font::get_normalized_widths_codes(&subset_font, &width_entries);

                Some(RuntimeSubsetInfo {
                    original_font: pdf_font.parsed_font.clone(),
                    subset_font_bytes: subset.bytes,
                    cid_to_unicode_map,
                    widths_list: widths,
                    ascent: subset_font.font_metrics.ascent as i64,
                    descent: subset_font.font_metrics.descent as i64,
                    gid_remap,
                    was_subset: true,
                })
            } else {
                warnings.push(PdfWarnMsg::error(0, 0, 
                    format!("Failed to parse subset font for {}", font_id.0)));
                None
            }
        }
        Err(e) => {
            warnings.push(PdfWarnMsg::error(0, 0, 
                format!("Failed to subset font {}: {}", font_id.0, e)));
            None
        }
    }
}

/// Create runtime info using the full font without subsetting
/// This is used as a fallback when subsetting fails or is disabled
fn create_full_font_runtime_info(
    font_id: &FontId,
    pdf_font: &crate::font::PdfFont,
    glyph_usage: &BTreeMap<u16, String>,
    warnings: &mut Vec<PdfWarnMsg>,
) -> RuntimeSubsetInfo {
    // The font program embedded as /FontFile2 (or /FontFile3) *is* these bytes.
    // `ParsedFont::from_bytes` guarantees they're retained; a face that lost them
    // cannot be embedded, and writing a zero-length font stream produces a PDF that
    // readers reject outright ("Cannot extract the embedded font"). Report it as an
    // error and let the caller decide — never embed silently-empty font data.
    #[cfg(feature = "text_layout")]
    let font_bytes = pdf_font
        .parsed_font
        .source_bytes()
        .map(|fb| fb.as_slice().to_vec())
        .unwrap_or_default();
    #[cfg(not(feature = "text_layout"))]
    let font_bytes = pdf_font.parsed_font.original_bytes.clone();

    if font_bytes.is_empty() {
        warnings.push(PdfWarnMsg::error(
            0,
            0,
            format!(
                "font {} has no source bytes and will NOT be embedded; construct it with \
                 printpdf::ParsedFont::from_bytes so the sfnt bytes are retained",
                font_id.0
            ),
        ));
    }

    #[cfg(feature = "text_layout")]
    let font_index = pdf_font.parsed_font.original_index;
    #[cfg(not(feature = "text_layout"))]
    let font_index = pdf_font.parsed_font.font_index as usize;

    // A collection (`ttcf`) is not a valid font program: repackage the selected face
    // as a standalone sfnt. (The face keeps its glyph ids, so nothing downstream —
    // codes, /W, ToUnicode — changes.) If extraction fails, embed the collection
    // as-is and say so, rather than silently shipping bytes readers reject.
    let font_bytes = if font_bytes.get(..4) == Some(b"ttcf".as_slice()) {
        match crate::font::extract_collection_face(&font_bytes, font_index) {
            Some(face) => face,
            None => {
                warnings.push(PdfWarnMsg::error(
                    0,
                    0,
                    format!(
                        "font {}: cannot extract face {} from font collection; embedding \
                         the whole collection, which most PDF readers reject",
                        font_id.0, font_index
                    ),
                ));
                font_bytes
            }
        }
    } else {
        font_bytes
    };

    // For a CID-keyed CFF the Identity-H codes must be the charset's CIDs, not glyph ids:
    // spec-following viewers resolve every code through the embedded charset, which is not
    // identity in real fonts. `None` for glyf and name-keyed CFF fonts, where code == gid.
    //
    // Index 0: `font_bytes` is a single face at this point (see above).
    let gid_to_code = crate::font::cff_charset_gid_to_cid_map(&font_bytes, 0);

    let coded_glyphs: Vec<(u16, u16, String)> = {
        let mut v: Vec<(u16, u16, String)> = glyph_usage
            .iter()
            .map(|(gid, s)| {
                let code = gid_to_code
                    .as_ref()
                    .and_then(|m| m.get(gid).copied())
                    .unwrap_or(*gid);
                (code, *gid, s.clone())
            })
            .collect();
        // /W run groups and ToUnicode bfranges need ascending codes; charset CIDs
        // need not ascend with gids.
        v.sort_by_key(|a| a.0);
        v
    };

    let coded_unicode: Vec<(u16, String)> = coded_glyphs
        .iter()
        .map(|(code, _, s)| (*code, s.clone()))
        .collect();
    let cid_to_unicode_map = crate::font::generate_cmap_string(
        &pdf_font.parsed_font,
        font_id,
        &coded_unicode
    );

    let width_entries: Vec<(u16, u16)> = coded_glyphs
        .iter()
        .map(|(code, gid, _)| (*code, *gid))
        .collect();
    let widths = get_normalized_widths(&pdf_font.parsed_font, &width_entries);

    RuntimeSubsetInfo {
        original_font: pdf_font.parsed_font.clone(),
        subset_font_bytes: font_bytes,
        cid_to_unicode_map,
        widths_list: widths,
        ascent: pdf_font.parsed_font.font_metrics.ascent as i64,
        descent: pdf_font.parsed_font.font_metrics.descent as i64,
        // No renumbering happened, but for CID-keyed CFF the content stream must
        // still emit charset CIDs instead of gids — thread the full map through the
        // same remap mechanism. Empty (= codes stay original gids) otherwise.
        gid_remap: gid_to_code.unwrap_or_default(),
        was_subset: false,
    }
}

/// Look up the advance width for a glyph ID, normalized to 1000 units per em:
/// the glyph's `/W` width, i.e. the advance a PDF viewer moves the pen by.
pub(crate) fn get_scaled_glyph_width(font: &crate::font::ParsedFont, gid: u16) -> i64 {
    // one definition for the /W array, the glyph-run merger and `show_placed_glyphs`
    #[cfg(feature = "text_layout")]
    return crate::text::glyph_pdf_width(font, gid);

    #[cfg(not(feature = "text_layout"))]
    {
        let raw_width = font.get_glyph_width(gid);
        let units_per_em = font.pdf_font_metrics.units_per_em as f32;
        raw_width
            .map(|w| (w as f32 * 1000.0 / units_per_em) as i64)
            .unwrap_or(0)
    }
}

/// Generate the CID `/W` array with run-length encoding, from entries of
/// `(Identity-H code, gid to fetch the width of)` sorted ascending by code.
///
/// Code == gid except for CID-keyed CFF fonts, where the code is the CID the embedded
/// charset assigns to the glyph (see `font::cff_charset_gid_to_cid_map`).
fn get_normalized_widths(
    font: &crate::font::ParsedFont,
    entries: &[(u16, u16)],
) -> Vec<lopdf::Object> {
    let mut widths_list = Vec::new();
    let mut current_low_code = 0u16;
    let mut current_high_code = 0u16;
    let mut current_width_vec: Vec<i64> = Vec::new();

    for &(code, gid) in entries {
        let glyph_width = get_scaled_glyph_width(font, gid);

        if current_width_vec.is_empty() {
            current_low_code = code;
            current_high_code = code;
            current_width_vec.push(glyph_width);
        } else if current_high_code.checked_add(1) == Some(code) {
            current_high_code = code;
            current_width_vec.push(glyph_width);
        } else {
            widths_list.push(lopdf::Object::Integer(current_low_code as i64));
            widths_list.push(lopdf::Object::Array(
                current_width_vec.iter().map(|w| lopdf::Object::Integer(*w)).collect(),
            ));
            current_low_code = code;
            current_high_code = code;
            current_width_vec = vec![glyph_width];
        }
    }

    if !current_width_vec.is_empty() {
        widths_list.push(lopdf::Object::Integer(current_low_code as i64));
        widths_list.push(lopdf::Object::Array(
            current_width_vec.iter().map(|w| lopdf::Object::Integer(*w)).collect(),
        ));
    }

    widths_list
}

fn font_program_stream(
    mut dictionary: LoDictionary,
    program: Vec<u8>,
    requires_length1: bool,
) -> LoStream {
    // ISO 32000 defines /Length as the encoded stream size and /Length1 as the
    // decoded TrueType program size. lopdf updates /Length when it applies
    // /FlateDecode, so preserve the original size before handing it the stream.
    if requires_length1 {
        dictionary.set("Length1", Integer(program.len() as i64));
    }

    LoStream::new(dictionary, program).with_compression(true)
}

/// The subset tag of the font with the id `id` (ISO 32000-1, 9.6.4): six uppercase letters. The
/// first six characters of an id from [`FontId::new`] are such letters. Other ids (`F5` of a
/// replaced standard font, `F<hash>` of a font of an HTML layout) get letters made from a hash of
/// the id, the same in every run.
fn subset_tag(id: &str) -> String {
    if let Some(head) = id.get(0..6).filter(|head| head.bytes().all(|b| b.is_ascii_uppercase())) {
        return head.to_string();
    }
    // FNV-1a
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in id.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (0..6)
        .map(|_| {
            let letter = char::from(b'A' + (hash % 26) as u8);
            hash /= 26;
            letter
        })
        .collect()
}

fn add_subset_font_to_pdf(
    doc: &mut lopdf::Document,
    font_id: &FontId,
    subset_info: &RuntimeSubsetInfo,
) -> LoDictionary {
    let font_name = subset_info.original_font
        .font_name
        .clone()
        .unwrap_or(font_id.0.clone());

    // The `XXXXXX+` subset tag (ISO 32000-1, 9.6.4) marks a font program whose glyph
    // complement was reduced. It must NOT appear on a full embed — and it must appear
    // identically on /BaseFont (both levels) and the descriptor's /FontName, which are
    // required to match.
    let face_name = if subset_info.was_subset {
        format!("{}+{}", subset_tag(&font_id.0), font_name)
    } else {
        font_name.clone()
    };

    // The descendant subtype and the /FontFile key must describe what the embedded bytes are, so
    // decide from the sfnt magic of the program being written, not from `ParsedFont::font_type`,
    // which reports `TrueType` even for `OTTO` (CFF) faces.
    //
    // `font_tuple` is None when there is no font program to embed at all. A FontDescriptor
    // with *no* /FontFile entry is a legal non-embedded font that readers substitute for;
    // a /FontFile entry pointing at a zero-length stream is a corrupt font that they refuse
    // ("Cannot extract the embedded font ..."). Never emit the latter —
    // `create_full_font_runtime_info` has already logged that as an error.
    let program = &subset_info.subset_font_bytes;
    let has_font_program = !program.is_empty();

    // For a CID-keyed CFF, embed the bare `CFF ` table instead of the whole sfnt:
    // it is the only wrapper under which every viewer family resolves our
    // charset-CID codes the same way — see `font::extract_cid_keyed_cff` for the
    // full story. The extracted bytes are the verbatim table the codes were
    // derived from, so program and codes stay consistent by construction.
    let bare_cid_keyed_cff = crate::font::extract_cid_keyed_cff(program, 0);
    let is_otto = program.starts_with(b"OTTO");

    let (sub_type, font_tuple) = if let Some(cff_table) = bare_cid_keyed_cff {
        // A bare CFF font program goes in /FontFile3 as /Subtype /CIDFontType0C —
        // for bare table bytes (unlike a whole sfnt), that name is the truthful one.
        let font_tuple = has_font_program.then(|| {
            let font_stream = font_program_stream(
                LoDictionary::from_iter(vec![("Subtype", Name("CIDFontType0C".into()))]),
                cff_table,
                false,
            );

            ("FontFile3", Reference(doc.add_object(font_stream)))
        });

        ("CIDFontType0", font_tuple)
    } else if is_otto {
        // A whole OTTO sfnt (name-keyed CFF outlines: codes are glyph ids in every
        // viewer) goes in /FontFile3 as /Subtype /OpenType (PDF 1.6+).
        // /CIDFontType0C would be a lie: that name means a *bare* CFF table, not an sfnt.
        let font_tuple = has_font_program.then(|| {
            let font_stream = font_program_stream(
                LoDictionary::from_iter(vec![("Subtype", Name("OpenType".into()))]),
                program.clone(),
                false,
            );

            ("FontFile3", Reference(doc.add_object(font_stream)))
        });

        ("CIDFontType0", font_tuple)
    } else {
        let font_tuple = has_font_program.then(|| {
            let font_stream = font_program_stream(LoDictionary::new(), program.clone(), true);

            ("FontFile2", Reference(doc.add_object(font_stream)))
        });

        ("CIDFontType2", font_tuple)
    };

    // Font descriptor metrics (Ascent/Descent/FontBBox/CapHeight) are in glyph-space units of
    // 1/1000 em, but the font tables use the font's own units-per-em (often 2048): scale by
    // 1000/units_per_em.
    let upm = subset_info.original_font.pdf_font_metrics.units_per_em;
    let font_scale = if upm == 0 { 1.0 } else { 1000.0 / upm as f32 };
    let scale_i64 = |v: i64| (v as f32 * font_scale).round() as i64;
    let scale_i16 = |v: i16| (v as f32 * font_scale).round() as i64;

    let ascent_scaled = scale_i64(subset_info.ascent);
    let descent_scaled = scale_i64(subset_info.descent);
    let bbox_x_min = scale_i16(subset_info.original_font.pdf_font_metrics.x_min);
    let bbox_y_min = scale_i16(subset_info.original_font.pdf_font_metrics.y_min);
    let bbox_x_max = scale_i16(subset_info.original_font.pdf_font_metrics.x_max);
    let bbox_y_max = scale_i16(subset_info.original_font.pdf_font_metrics.y_max);

    // CapHeight: prefer the real OS/2 sCapHeight (font units, scaled to 1000/em).
    // Fall back to the scaled ascent when the font doesn't expose sCapHeight (or when
    // text_layout is disabled and metrics are unavailable) — still far better than 0.
    #[cfg(feature = "text_layout")]
    let cap_height = subset_info
        .original_font
        .font_metrics
        .cap_height
        .map(|c| (c * font_scale).round() as i64)
        .unwrap_or(ascent_scaled);
    #[cfg(not(feature = "text_layout"))]
    let cap_height = ascent_scaled;

    // ItalicAngle, Flags and StemV come from the font's tables: readers use them to synthesise
    // or substitute a face, and a bold italic that claims to be upright and regular is
    // substituted badly.
    let m = &subset_info.original_font.pdf_font_metrics;

    // ItalicAngle is the slant in degrees, counter-clockwise from vertical — so an italic
    // face is *negative*. hhea gives the caret slope as a rise/run vector.
    let italic_angle = if m.caret_slope_rise == 0 {
        0
    } else {
        (-(m.caret_slope_run as f32).atan2(m.caret_slope_rise as f32).to_degrees()).round() as i64
    };

    // FontDescriptor /Flags (PDF 32000-1 Table 123).
    //
    // Italic is decided from the caret slope alone. `pdf_font_metrics.font_flags` is
    // head.*flags*, NOT head.macStyle — its bit 1 means "left sidebearing point at x=0",
    // which most fonts set, so testing it flags every font as italic.
    const FLAG_NONSYMBOLIC: i64 = 1 << 5; // uses the standard Latin character set
    const FLAG_ITALIC: i64 = 1 << 6;
    let flags = FLAG_NONSYMBOLIC | if italic_angle != 0 { FLAG_ITALIC } else { 0 };

    // StemV is the vertical stem thickness. No font table carries it, so estimate it from
    // OS/2 usWeightClass the way PDF producers conventionally do: ~88 at weight 400,
    // ~166 at 700. Fall back to a constant when OS/2 is absent (usWeightClass 0).
    let stem_v = if m.us_weight_class == 0 {
        80
    } else {
        50 + ((m.us_weight_class as f32 / 65.0).powi(2)).round() as i64
    };

    LoDictionary::from_iter(vec![
        ("Type", Name("Font".into())),
        ("Subtype", Name("Type0".into())),
        ("BaseFont", Name(face_name.clone().into_bytes())),
        ("Encoding", Name("Identity-H".into())),
        (
            "ToUnicode",
            Reference(doc.add_object(LoStream::new(
                LoDictionary::new(),
                subset_info.cid_to_unicode_map.as_bytes().to_vec(),
            ))),
        ),
        (
            "DescendantFonts",
            Array(vec![Dictionary(LoDictionary::from_iter(
                vec![
                    ("Type", Name("Font".into())),
                    ("BaseFont", Name(face_name.clone().into_bytes())),
                    ("Subtype", Name(sub_type.into())),
                    (
                        "CIDSystemInfo",
                        Dictionary(LoDictionary::from_iter(vec![
                            ("Registry", LoString("Adobe".into(), Literal)),
                            ("Ordering", LoString("Identity".into(), Literal)),
                            ("Supplement", Integer(0)),
                        ])),
                    ),
                    ("W", Array(subset_info.widths_list.clone())),
                    ("DW", Integer(DEFAULT_CHARACTER_WIDTH)),
                    (
                        "FontDescriptor",
                        Reference(doc.add_object(LoDictionary::from_iter(
                            [
                                ("Type", Name("FontDescriptor".into())),
                                ("FontName", Name(face_name.clone().into_bytes())),
                                ("Ascent", Integer(ascent_scaled)),
                                ("Descent", Integer(descent_scaled)),
                                ("CapHeight", Integer(cap_height)),
                                ("ItalicAngle", Integer(italic_angle)),
                                ("Flags", Integer(flags)),
                                ("StemV", Integer(stem_v)),
                                (
                                    "FontBBox",
                                    Array(vec![
                                        Integer(bbox_x_min),
                                        Integer(bbox_y_min),
                                        Integer(bbox_x_max),
                                        Integer(bbox_y_max),
                                    ]),
                                ),
                            ]
                            .into_iter()
                            .chain(font_tuple),
                        ))),
                    ),
                ]
                .into_iter()
                .chain(
                    // Identity is the spec default, but only CIDFontType2 may carry
                    // the key at all — writing it explicitly costs nothing and keeps
                    // strict validators quiet. CIDFontType0 resolves CIDs through the
                    // CFF charset instead (which is why the codes we emit are charset
                    // CIDs for CID-keyed faces — see RuntimeSubsetInfo::gid_remap).
                    (sub_type == "CIDFontType2")
                        .then(|| ("CIDToGIDMap", Name("Identity".into()))),
                ),
            ))]),
        ),
    ])
}

fn docinfo_to_dict(m: &PdfDocumentInfo) -> LoDictionary {
    let trapping = if m.trapped { "True" } else { "False" };
    let gts_pdfx_version = m.conformance.get_identifier_string();

    let info_mod_date = crate::utils::to_pdf_time_stamp_metadata(&m.modification_date);
    let info_create_date = crate::utils::to_pdf_time_stamp_metadata(&m.creation_date);

    let creation_date = LoString(info_create_date.into_bytes(), Literal);
    let identifier = LoString(m.identifier.as_bytes().to_vec(), Literal);

    let mut dict = LoDictionary::from_iter(vec![
        ("Trapped", trapping.into()),
        ("CreationDate", creation_date),
        ("ModDate", LoString(info_mod_date.into_bytes(), Literal)),
        ("Title", encode_text_to_utf16be(&m.document_title)),
        ("Author", encode_text_to_utf16be(&m.author)),
        ("Creator", encode_text_to_utf16be(&m.creator)),
        ("Producer", encode_text_to_utf16be(&m.producer)),
        ("Subject", encode_text_to_utf16be(&m.subject)),
        ("Identifier", identifier),
        ("Keywords", encode_text_to_utf16be(&m.keywords.join(","))),
    ]);
    // `/GTS_PDFXVersion` names a PDF/X standard; a PDF/A file has no use for it.
    if !m.conformance.is_pdfa() {
        dict.set("GTS_PDFXVersion", LoString(gts_pdfx_version.into(), Literal));
    }
    dict
}

fn icc_to_stream(val: &IccProfile) -> LoStream {
    use lopdf::{Dictionary as LoDictionary, Object::*, Stream as LoStream};

    let (num_icc_fields, alternate) = match val.icc_type {
        IccProfileType::Cmyk => (4, "DeviceCMYK"),
        IccProfileType::Rgb => (3, "DeviceRGB"),
        IccProfileType::Greyscale => (1, "DeviceGray"),
    };

    let mut stream_dict = LoDictionary::from_iter(vec![
        ("N", Integer(num_icc_fields)),
        ("Length", Integer(val.icc.len() as i64)),
    ]);

    if val.has_alternate {
        stream_dict.set("Alternate", Name(alternate.into()));
    }

    if val.has_range {
        stream_dict.set(
            "Range",
            Array(vec![
                Real(0.0),
                Real(1.0),
                Real(0.0),
                Real(1.0),
                Real(0.0),
                Real(1.0),
                Real(0.0),
                Real(1.0),
            ]),
        );
    }

    LoStream::new(stream_dict, val.icc.clone())
}

fn link_annotation_to_dict(la: &LinkAnnotation, page_ids: &[lopdf::ObjectId]) -> LoDictionary {
    let ll = la.rect.lower_left();
    let ur = la.rect.upper_right();

    let mut dict: LoDictionary = LoDictionary::new();
    dict.set("Type", Name("Annot".into()));
    dict.set("Subtype", Name("Link".into()));
    dict.set(
        "Rect",
        Array(vec![
            Object::from(ll.x.0),
            Object::from(ll.y.0),
            Object::from(ur.x.0),
            Object::from(ur.y.0),
        ]),
    );
    dict.set("A", Dictionary(actions_to_dict(&la.actions, page_ids)));
    dict.set(
        "Border",
        Array(la.border.to_array().into_iter().map(Object::from).collect()),
    );
    dict.set(
        "C",
        Array(
            color_array_to_f32(&la.color)
                .into_iter()
                .map(Object::from)
                .collect(),
        ),
    );
    dict.set("H", Name(la.highlighting.get_id().into()));
    if let Some(contents) = &la.contents {
        dict.set("Contents", crate::text_string::object(contents));
    }
    dict
}

fn actions_to_dict(a: &Actions, page_ids: &[lopdf::ObjectId]) -> LoDictionary {
    let mut dict = LoDictionary::new();
    dict.set("S", Name(a.get_action_type_id().into()));
    match a {
        Actions::Goto(destination) => {
            dict.set("D", destination_to_obj(destination, page_ids));
        }
        Actions::Uri(uri) => {
            dict.set("URI", LoString(uri.clone().into_bytes(), Literal));
        }
    }
    dict
}

fn destination_to_obj(d: &Destination, page_ids: &[lopdf::ObjectId]) -> lopdf::Object {
    match d {
        Destination::Xyz {
            page,
            left,
            top,
            zoom,
        } => Array(vec![
            page_ids
                .get(page.saturating_sub(1))
                .copied()
                .map(Reference)
                .unwrap_or(Null),
            Name("XYZ".into()),
            left.map(Object::from).unwrap_or(Null),
            top.map(Object::from).unwrap_or(Null),
            zoom.map(Object::from).unwrap_or(Null),
        ]),
    }
}

fn color_array_to_f32(c: &ColorArray) -> Vec<f32> {
    match c {
        ColorArray::Transparent => Vec::new(),
        ColorArray::Gray(arr) => arr.to_vec(),
        ColorArray::Rgb(arr) => arr.to_vec(),
        ColorArray::Cmyk(arr) => arr.to_vec(),
    }
}

/// Encodes `text` as a PDF text string: UTF-16BE with a byte order mark, as a hex string.
fn encode_text_to_utf16be(text: &str) -> lopdf::Object {
    if text.is_empty() {
        return lopdf::Object::string_literal("");
    }

    lopdf::Object::String(crate::text_string::utf16be(text), Hexadecimal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphics::{PaintMode, WindingOrder};
    use crate::units::Pt;

    #[test]
    fn subset_tags_are_six_uppercase_letters() {
        let random = FontId::new();
        assert_eq!(super::subset_tag(&random.0), random.0[..6]);
        for id in ["F5", "F13", "F12345678901234567890", "", "abcdefgh"] {
            let tag = super::subset_tag(id);
            assert_eq!(tag.len(), 6, "{id}");
            assert!(tag.bytes().all(|b| b.is_ascii_uppercase()), "{id}: {tag}");
            assert_eq!(tag, super::subset_tag(id), "{id}");
        }
        assert_ne!(super::subset_tag("F5"), super::subset_tag("F6"));
    }

    fn rect_with(mode: Option<PaintMode>, winding: Option<WindingOrder>) -> crate::Rect {
        crate::Rect {
            x: Pt(0.0),
            y: Pt(0.0),
            width: Pt(10.0),
            height: Pt(10.0),
            mode,
            winding_order: winding,
        }
    }

    fn operators(ops: &[LoOp]) -> Vec<String> {
        ops.iter().map(|o| o.operator.clone()).collect()
    }

    // `rectangle_to_stream_ops` must honor `rectangle.mode` (emit S/f/B/B*), not always `n`,
    // which would make the rectangle invisible.
    #[test]
    fn rectangle_honors_paint_mode() {
        // Fill
        let ops = rectangle_to_stream_ops(&rect_with(Some(PaintMode::Fill), None));
        assert_eq!(operators(&ops), vec!["re", "f"]);

        // Stroke
        let ops = rectangle_to_stream_ops(&rect_with(Some(PaintMode::Stroke), None));
        assert_eq!(operators(&ops), vec!["re", "S"]);

        // FillStroke
        let ops = rectangle_to_stream_ops(&rect_with(Some(PaintMode::FillStroke), None));
        assert_eq!(operators(&ops), vec!["re", "B"]);

        // Fill with even-odd winding
        let ops = rectangle_to_stream_ops(&rect_with(Some(PaintMode::Fill), Some(WindingOrder::EvenOdd)));
        assert_eq!(operators(&ops), vec!["re", "f*"]);

        // Clip ends the path with `n` after setting the clip operator.
        let ops = rectangle_to_stream_ops(&rect_with(Some(PaintMode::Clip), None));
        assert_eq!(operators(&ops), vec!["re", "W", "n"]);

        // No mode: no paint, optional clip via winding_order.
        let ops = rectangle_to_stream_ops(&rect_with(None, None));
        assert_eq!(operators(&ops), vec!["re", "n"]);
    }
}

/// WinAnsi encoding of built-in-font text: the bytes must be WinAnsi, not UTF-8.
#[cfg(test)]
mod win_ansi_tests {
    use super::encode_win_ansi as encode;

    #[test]
    fn ascii_is_unchanged() {
        assert_eq!(encode("Hello, World!"), b"Hello, World!".to_vec());
    }

    #[test]
    fn win_ansi_char_is_the_inverse_of_win_ansi_byte() {
        for code in 0u8..=255 {
            let c = crate::text::win_ansi_char(code);
            if c != '\u{FFFD}' && !c.is_control() {
                assert_eq!(crate::text::win_ansi_byte(c), Some(code), "code {code:#04x}");
            }
        }
        // the six undefined codes of the 0x80..=0x9F block, and the control codes
        for code in [0x7F, 0x81, 0x8D, 0x8F, 0x90, 0x9D, 0x00, 0x1F] {
            assert_eq!(crate::text::win_ansi_char(code), '\u{FFFD}');
        }
    }

    #[test]
    fn accented_names_become_single_winansi_bytes() {
        // These are the bytes any WinAnsi reader expects — NOT the UTF-8 bytes.
        assert_eq!(encode("é"), vec![0xE9]);
        assert_eq!(encode("ü"), vec![0xFC]);
        assert_eq!(encode("ñ"), vec![0xF1]);
        assert_eq!(encode("ç"), vec![0xE7]);
        assert_eq!(encode("José"), vec![b'J', b'o', b's', 0xE9]);
        assert_eq!(encode("Grüße"), vec![b'G', b'r', 0xFC, 0xDF, b'e']);
    }

    #[test]
    fn typographic_punctuation_becomes_single_winansi_bytes() {
        // 0x80..=0x9F is where WinAnsi diverges from Latin-1.
        assert_eq!(encode("“"), vec![0x93]); // left double quote
        assert_eq!(encode("”"), vec![0x94]); // right double quote
        assert_eq!(encode("’"), vec![0x92]); // right single quote
        assert_eq!(encode("–"), vec![0x96]); // en dash
        assert_eq!(encode("—"), vec![0x97]); // em dash
        assert_eq!(encode("…"), vec![0x85]); // ellipsis
        assert_eq!(encode("•"), vec![0x95]); // bullet
        assert_eq!(encode("€"), vec![0x80]); // euro
        assert_eq!(encode("™"), vec![0x99]); // trademark
        // ...while these live in the Latin-1 range and pass straight through.
        assert_eq!(encode("×"), vec![0xD7]); // multiplication sign
        assert_eq!(encode("·"), vec![0xB7]); // middle dot
    }

    #[test]
    fn does_not_emit_utf8_for_non_ascii() {
        // `é` must not come out as the two UTF-8 bytes `C3 A9`.
        assert_ne!(encode("é"), vec![0xC3, 0xA9]);
        assert_ne!(encode("–"), vec![0xE2, 0x80, 0x93]);
    }

    #[test]
    fn unrepresentable_characters_do_not_corrupt_the_stream() {
        // WinAnsi is single-byte: a CJK character has no encoding. It must not silently
        // become multiple bytes, which would shift every subsequent glyph.
        assert_eq!(encode("世"), vec![b'?']);
        assert_eq!(encode("a世b"), vec![b'a', b'?', b'b']);
    }

    #[test]
    fn every_encoded_character_is_exactly_one_byte() {
        for text in ["Hello", "José", "Grüße", "€ — …", "世界"] {
            assert_eq!(
                encode(text).len(),
                text.chars().count(),
                "WinAnsi is a single-byte encoding; {text:?} must not change length"
            );
        }
    }
}
