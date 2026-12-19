//! The rules of PDF/UA-1 (ISO 14289-1) that can be decided without reading the content: the
//! `ua-` rules of the `pdfua-1` profile.
//!
//! Whether every piece of content is tagged or an artifact, the reading order and the
//! semantics of headings, lists and tables need the content streams and are not checked.

use std::collections::HashSet;

use lopdf::{Dictionary, Document, Object, ObjectId};

use super::util::{look, name_text, resolve, text_string, Look};
use super::{xmp, Loc, Run};

/// The most structure elements that are visited.
const MAX_ELEMENTS: usize = 1_000_000;
/// The deepest structure tree that is followed.
const MAX_DEPTH: usize = 256;
/// The most steps through the role map for one type.
const MAX_ROLE_HOPS: usize = 16;
/// The most annotations of a page that are checked.
const MAX_ANNOTATIONS: usize = 10_000;

/// The standard structure types of ISO 32000-1, 14.8.4.
const STANDARD_TYPES: &[&[u8]] = &[
    b"Document", b"Part", b"Art", b"Sect", b"Div", b"BlockQuote", b"Caption", b"TOC", b"TOCI",
    b"Index", b"NonStruct", b"Private", b"P", b"H", b"H1", b"H2", b"H3", b"H4", b"H5", b"H6",
    b"L", b"LI", b"Lbl", b"LBody", b"Table", b"TR", b"TH", b"TD", b"THead", b"TBody", b"TFoot",
    b"Span", b"Quote", b"Note", b"Reference", b"BibEntry", b"Code", b"Link", b"Annot", b"Ruby",
    b"RB", b"RT", b"RP", b"Warichu", b"WT", b"WP", b"Figure", b"Formula", b"Form",
];

/// The XMP metadata: `pdfuaid:part` and `dc:title`.
pub(super) fn check_xmp(run: &mut Run<'_>, text: &str, loc: Loc) {
    match xmp::pdfua_part(text) {
        None => run.sink.error(
            "ua-id-missing",
            loc,
            "the XMP metadata has no pdfuaid:part".to_string(),
        ),
        Some(p) if p != "1" => run.sink.error(
            "ua-id-mismatch",
            loc,
            format!("pdfuaid:part is {p}, but the profile is PDF/UA-1"),
        ),
        Some(_) => {}
    }
    if xmp::dc_title(text).is_none() {
        run.sink.error(
            "ua-title-missing",
            loc,
            "the XMP metadata has no dc:title".to_string(),
        );
    }
}

/// The catalog: tagging, the title in the window, the language and the structure tree.
pub(super) fn check_catalog(run: &mut Run<'_>, loc: Loc, catalog: &Dictionary) {
    let doc = run.doc;
    if look(doc, catalog, "Metadata").is_absent() {
        run.sink.error(
            "ua-id-missing",
            loc,
            "the catalog has no /Metadata (XMP), so the file has no pdfuaid:part".to_string(),
        );
        run.sink.error(
            "ua-title-missing",
            loc,
            "the catalog has no /Metadata (XMP), so the file has no dc:title".to_string(),
        );
    }

    let mark_info = look(doc, catalog, "MarkInfo").dict();
    let marked = mark_info.and_then(|m| look(doc, m, "Marked").boolean());
    if marked != Some(true) {
        run.sink.error(
            "ua-not-tagged",
            loc,
            "/MarkInfo /Marked of the catalog is not true".to_string(),
        );
    }
    if mark_info.and_then(|m| look(doc, m, "Suspects").boolean()) == Some(true) {
        run.sink.error(
            "ua-suspects",
            loc,
            "/MarkInfo /Suspects is true: the structure may be wrong".to_string(),
        );
    }

    let display_title = look(doc, catalog, "ViewerPreferences")
        .dict()
        .and_then(|v| look(doc, v, "DisplayDocTitle").boolean());
    if display_title != Some(true) {
        run.sink.error(
            "ua-display-doc-title",
            loc,
            "/ViewerPreferences /DisplayDocTitle is not true, so viewers show the file name \
             instead of the title"
                .to_string(),
        );
    }

    let lang = look(doc, catalog, "Lang").string().map(text_string);
    if lang.as_deref().map_or(true, |l| l.trim().is_empty()) {
        run.sink.warn(
            "ua-lang-missing",
            loc,
            "the catalog has no /Lang; the language of the text must be given elsewhere"
                .to_string(),
        );
    }

    match look(doc, catalog, "StructTreeRoot") {
        Look::Found(id, Object::Dictionary(root)) => check_structure(run, id, root),
        _ => run.sink.error(
            "ua-not-tagged",
            loc,
            "the catalog has no /StructTreeRoot".to_string(),
        ),
    }
}

/// The elements of the structure tree: each type is standard or mapped to one, and each figure
/// and formula has alternative text.
fn check_structure(run: &mut Run<'_>, root_id: Option<ObjectId>, root: &Dictionary) {
    let doc = run.doc;
    let role_map = look(doc, root, "RoleMap").dict();
    if let Some(map) = role_map {
        for (key, _) in map.iter() {
            if STANDARD_TYPES.contains(&key.as_slice()) {
                run.sink.error(
                    "ua-standard-type-remapped",
                    Loc::at(None, root_id),
                    format!("the role map maps the standard structure type /{}", name_text(key)),
                );
            }
        }
    }
    let mut seen: HashSet<ObjectId> = HashSet::new();
    let mut visited = 0usize;
    // (kids, depth)
    let mut stack: Vec<(&Object, usize)> = Vec::new();
    if let Ok(k) = root.get(b"K") {
        stack.push((k, 0));
    }
    while let Some((object, depth)) = stack.pop() {
        if depth > MAX_DEPTH {
            run.sink
                .limit("the structure tree is deeper than 256 levels; deeper elements were not checked");
            continue;
        }
        let found = resolve(doc, object);
        if let Look::Found(Some(id), _) = found {
            if !seen.insert(id) {
                continue;
            }
        }
        match found.object() {
            Some(Object::Array(items)) => {
                for item in items.iter().rev() {
                    stack.push((item, depth));
                }
            }
            Some(Object::Dictionary(element)) => {
                // Marked-content and object references are leaves.
                let kind = look(doc, element, "Type").name();
                if matches!(kind, Some(b"MCR" | b"OBJR"))
                    || element.has(b"MCID")
                    || element.has(b"Obj")
                {
                    continue;
                }
                visited = visited.saturating_add(1);
                if visited > MAX_ELEMENTS {
                    run.sink.limit(
                        "the limit of 1,000,000 structure elements was reached; the others were \
                         not checked",
                    );
                    break;
                }
                let loc = Loc::at(None, found.id().or(root_id));
                match look(doc, element, "S").name() {
                    Some(role) => check_element(run, loc, element, role, role_map),
                    None => run.sink.error(
                        "ua-role-unmapped",
                        loc,
                        "a structure element has no /S".to_string(),
                    ),
                }
                if let Ok(k) = element.get(b"K") {
                    stack.push((k, depth.saturating_add(1)));
                }
            }
            _ => {}
        }
    }
}

fn check_element(
    run: &mut Run<'_>,
    loc: Loc,
    element: &Dictionary,
    role: &[u8],
    role_map: Option<&Dictionary>,
) {
    let doc = run.doc;
    let Some(standard) = standard_type(doc, role, role_map) else {
        run.sink.once(
            super::Severity::Error,
            "ua-role-unmapped",
            name_text(role),
            loc,
            format!(
                "the structure type /{} is not a standard type and the role map does not map it \
                 to one",
                name_text(role)
            ),
        );
        return;
    };
    if matches!(standard.as_slice(), b"Figure" | b"Formula") {
        let has_text = |key: &str| {
            look(doc, element, key)
                .string()
                .is_some_and(|s| !text_string(s).trim().is_empty())
        };
        if !has_text("Alt") && !has_text("ActualText") {
            run.sink.error(
                "ua-figure-alt-missing",
                loc,
                format!(
                    "a {} element has no /Alt or /ActualText",
                    name_text(&standard)
                ),
            );
        }
    }
}

/// The standard type that `role` is or that the role map maps it to.
fn standard_type(doc: &Document, role: &[u8], role_map: Option<&Dictionary>) -> Option<Vec<u8>> {
    let mut current = role.to_vec();
    for _ in 0..MAX_ROLE_HOPS {
        if STANDARD_TYPES.contains(&current.as_slice()) {
            return Some(current);
        }
        let next = role_map?.get(&current).ok()?;
        current = resolve(doc, next).name()?.to_vec();
    }
    None
}

/// The annotations of a page: each is in the structure tree, a link has a description, and the
/// tab order follows the structure.
pub(super) fn check_page(run: &mut Run<'_>, n: usize, id: Option<ObjectId>, page: &Dictionary) {
    let doc = run.doc;
    let Some(annots) = look(doc, page, "Annots").array() else {
        return;
    };
    let loc = Loc::at(Some(n), id);
    let mut any = false;
    for annot in annots.iter().take(MAX_ANNOTATIONS) {
        let found = resolve(doc, annot);
        let Some(d) = found.dict() else { continue };
        let subtype = look(doc, d, "Subtype").name().unwrap_or(b"");
        // Popups, printer's marks and trap networks are not part of the structure, and neither
        // are hidden annotations (flag 2).
        let hidden = look(doc, d, "F").integer().is_some_and(|f| f & 2 != 0);
        if hidden || matches!(subtype, b"Popup" | b"PrinterMark" | b"TrapNet") {
            continue;
        }
        any = true;
        let aloc = Loc::at(Some(n), found.id().or(id));
        if look(doc, d, "StructParent").integer().is_none() {
            run.sink.once(
                super::Severity::Error,
                "ua-annotation-not-tagged",
                n.to_string(),
                aloc,
                format!(
                    "a /{} annotation has no /StructParent, so it is not in the structure tree",
                    name_text(subtype)
                ),
            );
        }
        if subtype == b"Link" {
            let contents = look(doc, d, "Contents").string().map(text_string);
            if contents.as_deref().map_or(true, |c| c.trim().is_empty()) {
                run.sink.once(
                    super::Severity::Error,
                    "ua-link-contents-missing",
                    n.to_string(),
                    aloc,
                    "a link annotation has no /Contents that describes it".to_string(),
                );
            }
        }
    }
    if any && look(doc, page, "Tabs").name() != Some(b"S") {
        run.sink.error(
            "ua-tabs-missing",
            loc,
            "the page has annotations but no /Tabs /S".to_string(),
        );
    }
}
