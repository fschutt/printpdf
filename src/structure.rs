//! Tagged PDF: the logical structure of a document (ISO 32000-1, 14.7 and 14.8), which screen
//! readers, reflow and PDF/UA (ISO 14289-1) need.
//!
//! - [`StructureTree`] in [`PdfDocument::structure`](crate::PdfDocument::structure) lists the
//!   elements: headings, paragraphs, lists, tables, figures, links. Each names its parent; an
//!   element without a parent is a child of the structure tree root.
//! - Content belongs to an element when the ops that draw it are between
//!   [`Op::BeginStructElement`] and [`Op::EndStructElement`]. Elements nest in the content
//!   stream as they nest in the tree. To continue an element on another page, begin it again
//!   with the same id.
//! - Content that is not part of the text (page numbers, running heads, decoration) goes between
//!   [`Op::BeginArtifact`] and [`Op::EndArtifact`].
//! - A [`Op::LinkAnnotation`] inside an element becomes a kid of that element (`/OBJR`).
//! - The kids of an element are ordered as their content appears: page by page, op by op.
//!   Elements without content follow at the end of their parent, in the order of their ids.
//!
//! Saving numbers the marked content (MCIDs), writes the elements, the parent tree,
//! `/MarkInfo`, `/Lang`, `/StructParents` and `/Tabs /S` of the pages. With
//! [`StructureTree::pdf_ua`] it also writes `pdfuaid:part` and `/DisplayDocTitle`.
//!
//! ```rust
//! use printpdf::*;
//!
//! let mut doc = PdfDocument::new("Report");
//! doc.structure.lang = Some("en".to_string());
//! let document = doc.structure.add(StructElement::new(StructRole::Document, None));
//! let heading = doc.structure.add(StructElement::new(StructRole::H1, Some(document)));
//! let ops = vec![
//!     Op::BeginStructElement { id: heading },
//!     Op::StartTextSection,
//!     Op::SetFont { font: PdfFontHandle::Builtin(BuiltinFont::Helvetica), size: Pt(24.0) },
//!     Op::ShowText { items: vec![TextItem::Text("Report".to_string())] },
//!     Op::EndTextSection,
//!     Op::EndStructElement,
//! ];
//! doc.pages.push(PdfPage::new(Mm(210.0), Mm(297.0), ops));
//! let bytes = doc.save(&PdfSaveOptions::default(), &mut Vec::new());
//! assert!(bytes.windows(15).any(|w| w == b"/StructTreeRoot"));
//! ```

use std::collections::BTreeMap;

use lopdf::{
    Dictionary as LoDictionary, Document, Object,
    Object::{Array, Boolean, Integer, Name, Real, Reference},
    ObjectId,
};
use serde_derive::{Deserialize, Serialize};

use crate::{graphics::Rect, DictItem, Op, PdfWarnMsg};

/// Index of an element in [`StructureTree::elements`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct StructId(pub usize);

/// The logical structure of a document. Empty by default: a document without elements is not
/// tagged.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructureTree {
    /// The elements. A [`StructId`] is an index into this list.
    #[serde(default)]
    pub elements: Vec<StructElement>,
    /// The language of the document as a BCP 47 tag, such as `en-US`: `/Lang` of the catalog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// Claims PDF/UA-1: writes `pdfuaid:part` 1 into the XMP metadata and sets
    /// `/DisplayDocTitle`. The content must meet the other rules of the standard (alternative
    /// text for figures, headers for tables, embedded fonts, ...), which saving does not check.
    #[serde(default)]
    pub pdf_ua: bool,
}

impl StructureTree {
    /// Adds `element` and returns its id.
    pub fn add(&mut self, element: StructElement) -> StructId {
        self.elements.push(element);
        StructId(self.elements.len().saturating_sub(1))
    }

    /// Whether the tree has no elements, so the document is not tagged.
    pub fn is_empty(&self) -> bool {
        self.elements.is_empty()
    }
}

/// One element of the structure tree, such as a heading or a table cell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructElement {
    /// The kind of element: `/S`.
    pub role: StructRole,
    /// The element this one is part of. `None`: a child of the structure tree root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<StructId>,
    /// Alternative text, for a figure or formula: `/Alt`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt: Option<String>,
    /// The text that the content stands for, when it is not the text it draws: `/ActualText`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_text: Option<String>,
    /// The expansion of an abbreviation: `/E`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expansion: Option<String>,
    /// The language of the element, when it differs from the document: `/Lang`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// A title of the element: `/T`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// For a table header cell: which cells it is the header of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<TableScope>,
    /// For a table cell: the number of rows it spans, when more than one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_span: Option<u32>,
    /// For a table cell: the number of columns it spans, when more than one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col_span: Option<u32>,
    /// For a figure, formula or table: the box it covers on the page, in points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bbox: Option<Rect>,
}

impl StructElement {
    /// An element with `role` and `parent` and no other entries.
    pub fn new(role: StructRole, parent: Option<StructId>) -> Self {
        Self {
            role,
            parent,
            alt: None,
            actual_text: None,
            expansion: None,
            lang: None,
            title: None,
            scope: None,
            row_span: None,
            col_span: None,
            bbox: None,
        }
    }

    /// Sets the alternative text.
    pub fn with_alt(mut self, alt: impl Into<String>) -> Self {
        self.alt = Some(alt.into());
        self
    }

    /// Sets the language.
    pub fn with_lang(mut self, lang: impl Into<String>) -> Self {
        self.lang = Some(lang.into());
        self
    }
}

/// Which cells a table header cell (`TH`) is the header of: `/Scope`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TableScope {
    /// The cells of its row.
    Row,
    /// The cells of its column.
    Column,
    /// The cells of its row and its column.
    Both,
}

impl TableScope {
    fn name(self) -> &'static str {
        match self {
            TableScope::Row => "Row",
            TableScope::Column => "Column",
            TableScope::Both => "Both",
        }
    }
}

/// The standard structure types of ISO 32000-1, 14.8.4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[allow(missing_docs, clippy::upper_case_acronyms)]
pub enum StructRole {
    // Grouping elements
    Document,
    Part,
    Art,
    Sect,
    Div,
    BlockQuote,
    Caption,
    TOC,
    TOCI,
    Index,
    NonStruct,
    Private,
    // Paragraphs and headings
    P,
    H,
    H1,
    H2,
    H3,
    H4,
    H5,
    H6,
    // Lists
    L,
    LI,
    Lbl,
    LBody,
    // Tables
    Table,
    TR,
    TH,
    TD,
    THead,
    TBody,
    TFoot,
    // Inline elements
    Span,
    Quote,
    Note,
    Reference,
    BibEntry,
    Code,
    Link,
    Annot,
    Ruby,
    RB,
    RT,
    RP,
    Warichu,
    WT,
    WP,
    // Illustrations
    Figure,
    Formula,
    Form,
}

impl StructRole {
    /// Every standard structure type of ISO 32000-1, 14.8.4, in declaration order.
    pub const ALL: &'static [StructRole] = &[
        StructRole::Document,
        StructRole::Part,
        StructRole::Art,
        StructRole::Sect,
        StructRole::Div,
        StructRole::BlockQuote,
        StructRole::Caption,
        StructRole::TOC,
        StructRole::TOCI,
        StructRole::Index,
        StructRole::NonStruct,
        StructRole::Private,
        StructRole::P,
        StructRole::H,
        StructRole::H1,
        StructRole::H2,
        StructRole::H3,
        StructRole::H4,
        StructRole::H5,
        StructRole::H6,
        StructRole::L,
        StructRole::LI,
        StructRole::Lbl,
        StructRole::LBody,
        StructRole::Table,
        StructRole::TR,
        StructRole::TH,
        StructRole::TD,
        StructRole::THead,
        StructRole::TBody,
        StructRole::TFoot,
        StructRole::Span,
        StructRole::Quote,
        StructRole::Note,
        StructRole::Reference,
        StructRole::BibEntry,
        StructRole::Code,
        StructRole::Link,
        StructRole::Annot,
        StructRole::Ruby,
        StructRole::RB,
        StructRole::RT,
        StructRole::RP,
        StructRole::Warichu,
        StructRole::WT,
        StructRole::WP,
        StructRole::Figure,
        StructRole::Formula,
        StructRole::Form,
    ];

    /// Whether `name` is the name of a standard structure type.
    pub(crate) fn is_standard_name(name: &[u8]) -> bool {
        Self::ALL.iter().any(|role| role.name().as_bytes() == name)
    }

    /// The name of the type, written as `/S`.
    pub fn name(self) -> &'static str {
        use StructRole::*;
        match self {
            Document => "Document",
            Part => "Part",
            Art => "Art",
            Sect => "Sect",
            Div => "Div",
            BlockQuote => "BlockQuote",
            Caption => "Caption",
            TOC => "TOC",
            TOCI => "TOCI",
            Index => "Index",
            NonStruct => "NonStruct",
            Private => "Private",
            P => "P",
            H => "H",
            H1 => "H1",
            H2 => "H2",
            H3 => "H3",
            H4 => "H4",
            H5 => "H5",
            H6 => "H6",
            L => "L",
            LI => "LI",
            Lbl => "Lbl",
            LBody => "LBody",
            Table => "Table",
            TR => "TR",
            TH => "TH",
            TD => "TD",
            THead => "THead",
            TBody => "TBody",
            TFoot => "TFoot",
            Span => "Span",
            Quote => "Quote",
            Note => "Note",
            Reference => "Reference",
            BibEntry => "BibEntry",
            Code => "Code",
            Link => "Link",
            Annot => "Annot",
            Ruby => "Ruby",
            RB => "RB",
            RT => "RT",
            RP => "RP",
            Warichu => "Warichu",
            WT => "WT",
            WP => "WP",
            Figure => "Figure",
            Formula => "Formula",
            Form => "Form",
        }
    }
}

/// What the ops of a page mean for the structure tree, in the order of the ops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PageEvent {
    /// An element begins.
    Opened(StructId),
    /// A marked-content sequence of an element, with its MCID.
    Content(StructId, i64),
    /// The link annotation with this index (among the links of the page) belongs to an element.
    Link(StructId, usize),
}

/// The ops of a page with the structure ops replaced by marked content, and what they mean.
#[derive(Debug, Clone, Default)]
pub(crate) struct MarkedPage {
    pub ops: Vec<Op>,
    pub events: Vec<PageEvent>,
    /// The element of each MCID: the MCID is the index.
    pub mcids: Vec<StructId>,
}

/// What an op between a begin and an end op belongs to.
#[derive(Debug, Clone, Copy)]
enum Scope {
    Element(StructId),
    Artifact,
    /// An element id that is not in the tree: the content stays untagged.
    Unknown,
}

/// Replaces the structure ops of a page by marked content.
///
/// - The marked content of an element opens before the first op after its begin op (or after
///   the end of a nested element) and closes before the next structure op, so sequences never
///   nest and each piece of content has the MCID of its innermost element.
/// - An artifact is `/Artifact BMC ... EMC`.
/// - A begin op without an end op is closed at the end of the page; an end op without a begin
///   op is ignored.
pub(crate) fn mark_page(
    tree: &StructureTree,
    page: usize,
    ops: &[Op],
    warnings: &mut Vec<PdfWarnMsg>,
) -> MarkedPage {
    let mut marked = MarkedPage {
        ops: Vec::with_capacity(ops.len().saturating_add(8)),
        ..Default::default()
    };
    let mut stack: Vec<Scope> = Vec::new();
    let mut open = false;
    let mut links = 0usize;
    // Between `BI` and `EI` nothing may be inserted.
    let mut in_inline_image = false;

    for op in ops {
        match op {
            Op::BeginStructElement { .. } | Op::BeginArtifact => {
                if open {
                    marked.ops.push(Op::EndMarkedContent);
                    open = false;
                }
                let scope = match op {
                    Op::BeginStructElement { id } if id.0 < tree.elements.len() => {
                        marked.events.push(PageEvent::Opened(*id));
                        Scope::Element(*id)
                    }
                    Op::BeginStructElement { id } => {
                        warnings.push(PdfWarnMsg::warning(
                            page,
                            0,
                            format!(
                                "structure element {} is not in the structure tree; its \
                                 content is not tagged",
                                id.0
                            ),
                        ));
                        Scope::Unknown
                    }
                    _ => Scope::Artifact,
                };
                stack.push(scope);
            }
            Op::EndStructElement | Op::EndArtifact => {
                if open {
                    marked.ops.push(Op::EndMarkedContent);
                    open = false;
                }
                stack.pop();
            }
            Op::LinkAnnotation { .. } => {
                let element = stack.iter().rev().find_map(|s| match s {
                    Scope::Element(id) => Some(*id),
                    _ => None,
                });
                if let Some(id) = element {
                    marked.events.push(PageEvent::Link(id, links));
                }
                links = links.saturating_add(1);
                marked.ops.push(op.clone());
            }
            other if in_inline_image => {
                in_inline_image = !matches!(other, Op::EndInlineImage);
                marked.ops.push(other.clone());
            }
            other if changes_nesting(other) => {
                // The marked content of an element stays within one level of text objects and
                // other marked content: it closes here and opens again at the next op.
                if open {
                    marked.ops.push(Op::EndMarkedContent);
                    open = false;
                }
                marked.ops.push(other.clone());
            }
            other => {
                in_inline_image = matches!(other, Op::BeginInlineImage);
                if !open {
                    match stack.last() {
                        Some(Scope::Element(id)) => {
                            let mcid = i64::try_from(marked.mcids.len()).unwrap_or(i64::MAX);
                            let role = tree.elements.get(id.0).map_or("Span", |e| e.role.name());
                            marked.ops.push(Op::BeginMarkedContentWithProperties {
                                tag: role.to_string(),
                                properties: DictItem::Dict {
                                    map: BTreeMap::from([(
                                        "MCID".to_string(),
                                        DictItem::Int(mcid),
                                    )]),
                                },
                            });
                            marked.mcids.push(*id);
                            marked.events.push(PageEvent::Content(*id, mcid));
                            open = true;
                        }
                        Some(Scope::Artifact) => {
                            marked.ops.push(Op::BeginMarkedContent {
                                tag: "Artifact".to_string(),
                            });
                            open = true;
                        }
                        Some(Scope::Unknown) | None => {}
                    }
                }
                marked.ops.push(other.clone());
            }
        }
    }
    if open {
        marked.ops.push(Op::EndMarkedContent);
    }
    marked
}

/// Whether `op` begins or ends a text object or a marked-content sequence, which marked content
/// of an element must not cross.
fn changes_nesting(op: &Op) -> bool {
    matches!(
        op,
        Op::StartTextSection
            | Op::EndTextSection
            | Op::BeginMarkedContent { .. }
            | Op::BeginMarkedContentWithProperties { .. }
            | Op::BeginOptionalContent { .. }
            | Op::BeginLayer { .. }
            | Op::EndMarkedContent
            | Op::EndMarkedContentWithProperties
            | Op::EndOptionalContent
            | Op::EndLayer
    )
}

/// A kid of an element, as written into `/K`.
#[derive(Debug, Clone)]
enum Kid {
    Element(usize),
    Content {
        page: ObjectId,
        mcid: i64,
    },
    Annotation {
        page: ObjectId,
        annotation: ObjectId,
    },
}

/// The structure tree while the pages are written.
pub(crate) struct Tagging<'a> {
    tree: &'a StructureTree,
    root_id: ObjectId,
    element_ids: Vec<ObjectId>,
    /// The parents of the elements, with references out of range and cycles removed.
    parents: Vec<Option<usize>>,
    kids: Vec<Vec<Kid>>,
    listed: Vec<bool>,
    roots: Vec<usize>,
    parent_tree: Vec<(i64, Object)>,
    next_key: i64,
}

impl<'a> Tagging<'a> {
    /// Reserves the object ids of the tree. `None` when the tree has no elements.
    pub(crate) fn new(
        tree: &'a StructureTree,
        doc: &mut Document,
        warnings: &mut Vec<PdfWarnMsg>,
    ) -> Option<Self> {
        if tree.is_empty() {
            return None;
        }
        let n = tree.elements.len();
        let mut parents: Vec<Option<usize>> = tree
            .elements
            .iter()
            .enumerate()
            .map(|(i, e)| e.parent.map(|p| p.0).filter(|&p| p < n && p != i))
            .collect();
        // Cut each cycle of parents at the element where the walk meets it again.
        let mut state = vec![0u8; n];
        for start in 0..n {
            let mut path = Vec::new();
            let mut current = start;
            loop {
                match state.get(current).copied() {
                    Some(0) => {
                        if let Some(s) = state.get_mut(current) {
                            *s = 1;
                        }
                        path.push(current);
                        match parents.get(current).copied().flatten() {
                            Some(p) => current = p,
                            None => break,
                        }
                    }
                    Some(1) => {
                        if let Some(p) = parents.get_mut(current) {
                            *p = None;
                        }
                        warnings.push(PdfWarnMsg::warning(
                            0,
                            0,
                            format!(
                                "structure element {current} is its own ancestor; it is written \
                                 as a child of the structure tree root"
                            ),
                        ));
                        break;
                    }
                    _ => break,
                }
            }
            for v in path {
                if let Some(s) = state.get_mut(v) {
                    *s = 2;
                }
            }
        }
        Some(Self {
            tree,
            root_id: doc.new_object_id(),
            element_ids: (0..n).map(|_| doc.new_object_id()).collect(),
            parents,
            kids: vec![Vec::new(); n],
            listed: vec![false; n],
            roots: Vec::new(),
            parent_tree: Vec::new(),
            next_key: 0,
        })
    }

    fn element_ref(&self, index: usize) -> Object {
        self.element_ids
            .get(index)
            .map_or(Object::Null, |id| Reference(*id))
    }

    /// Lists `index` among the kids of its parent, and the parent among its own, unless they
    /// are listed already. An element is appended, as its content comes in reading order; with
    /// `by_id` it goes before the first element with a higher id instead, for an element
    /// without content (an empty table cell) that is listed after all pages.
    fn list(&mut self, index: usize, by_id: bool) {
        let place = |list: &mut Vec<Kid>, kid: Kid, id: usize| {
            let at = if by_id {
                list.iter()
                    .position(|k| matches!(k, Kid::Element(other) if *other > id))
                    .unwrap_or(list.len())
            } else {
                list.len()
            };
            list.insert(at, kid);
        };
        let mut current = index;
        while !self.listed.get(current).copied().unwrap_or(true) {
            if let Some(l) = self.listed.get_mut(current) {
                *l = true;
            }
            match self.parents.get(current).copied().flatten() {
                Some(parent) => {
                    if let Some(kids) = self.kids.get_mut(parent) {
                        place(kids, Kid::Element(current), current);
                    }
                    current = parent;
                }
                None => {
                    let at = if by_id {
                        self.roots.iter().position(|&r| r > current).unwrap_or(self.roots.len())
                    } else {
                        self.roots.len()
                    };
                    self.roots.insert(at, current);
                    break;
                }
            }
        }
    }

    /// The key of `/StructParents` of the page, if it has marked content.
    pub(crate) fn page_key(&mut self, marked: &MarkedPage) -> Option<i64> {
        if marked.mcids.is_empty() {
            return None;
        }
        let key = self.next_key;
        self.next_key = self.next_key.saturating_add(1);
        let elements = marked
            .mcids
            .iter()
            .map(|id| self.element_ref(id.0))
            .collect();
        self.parent_tree.push((key, Array(elements)));
        Some(key)
    }

    /// The key of `/StructParent` of a link annotation of `element`.
    pub(crate) fn annotation_key(&mut self, element: StructId) -> i64 {
        let key = self.next_key;
        self.next_key = self.next_key.saturating_add(1);
        self.parent_tree.push((key, self.element_ref(element.0)));
        key
    }

    /// Adds the content of a page to the kids of its elements. `links` are the object ids of the
    /// link annotations of the page, in the order of their ops.
    pub(crate) fn add_page(&mut self, page: ObjectId, marked: &MarkedPage, links: &[ObjectId]) {
        for event in &marked.events {
            let (element, kid) = match *event {
                PageEvent::Opened(id) => (id.0, None),
                PageEvent::Content(id, mcid) => (id.0, Some(Kid::Content { page, mcid })),
                PageEvent::Link(id, index) => match links.get(index) {
                    Some(annotation) => (
                        id.0,
                        Some(Kid::Annotation {
                            page,
                            annotation: *annotation,
                        }),
                    ),
                    None => continue,
                },
            };
            self.list(element, false);
            if let (Some(kid), Some(kids)) = (kid, self.kids.get_mut(element)) {
                kids.push(kid);
            }
        }
    }

    /// Writes the elements, the structure tree root and the parent tree, and sets
    /// `/StructTreeRoot`, `/MarkInfo`, `/Lang` and (with `pdf_ua`) `/ViewerPreferences` in
    /// `catalog`.
    pub(crate) fn write(mut self, doc: &mut Document, catalog: &mut LoDictionary, pdf_ua: bool) {
        for index in 0..self.element_ids.len() {
            self.list(index, true);
        }
        for (index, element) in self.tree.elements.iter().enumerate() {
            let parent = match self.parents.get(index).copied().flatten() {
                Some(p) => self.element_ref(p),
                None => Reference(self.root_id),
            };
            let kids: Vec<Object> = self
                .kids
                .get(index)
                .map(|kids| kids.iter().map(|kid| self.kid_object(kid)).collect())
                .unwrap_or_default();
            let mut dict = LoDictionary::from_iter(vec![
                ("Type", Name(b"StructElem".to_vec())),
                ("S", Name(element.role.name().as_bytes().to_vec())),
                ("P", parent),
                ("K", Array(kids)),
            ]);
            let texts = [
                ("Alt", &element.alt),
                ("ActualText", &element.actual_text),
                ("E", &element.expansion),
                ("Lang", &element.lang),
                ("T", &element.title),
            ];
            for (key, value) in texts {
                if let Some(value) = value {
                    dict.set(key, crate::text_string::object(value));
                }
            }
            let attributes = attributes(element);
            match attributes.len() {
                0 => {}
                1 => {
                    if let Some(a) = attributes.into_iter().next() {
                        dict.set("A", a);
                    }
                }
                _ => dict.set("A", Array(attributes)),
            }
            if let Some(id) = self.element_ids.get(index) {
                doc.set_object(*id, dict);
            }
        }

        let nums = self
            .parent_tree
            .iter()
            .flat_map(|(key, value)| [Integer(*key), value.clone()])
            .collect();
        let parent_tree = doc.add_object(LoDictionary::from_iter(vec![("Nums", Array(nums))]));
        let roots = self.roots.iter().map(|&r| self.element_ref(r)).collect();
        doc.set_object(
            self.root_id,
            LoDictionary::from_iter(vec![
                ("Type", Name(b"StructTreeRoot".to_vec())),
                ("K", Array(roots)),
                ("ParentTree", Reference(parent_tree)),
                ("ParentTreeNextKey", Integer(self.next_key)),
            ]),
        );

        catalog.set("StructTreeRoot", Reference(self.root_id));
        catalog.set(
            "MarkInfo",
            Object::Dictionary(LoDictionary::from_iter(vec![("Marked", Boolean(true))])),
        );
        if let Some(lang) = &self.tree.lang {
            catalog.set("Lang", crate::text_string::object(lang));
        }
        if pdf_ua {
            catalog.set(
                "ViewerPreferences",
                Object::Dictionary(LoDictionary::from_iter(vec![(
                    "DisplayDocTitle",
                    Boolean(true),
                )])),
            );
        }
    }

    fn kid_object(&self, kid: &Kid) -> Object {
        match *kid {
            Kid::Element(index) => self.element_ref(index),
            Kid::Content { page, mcid } => Object::Dictionary(LoDictionary::from_iter(vec![
                ("Type", Name(b"MCR".to_vec())),
                ("Pg", Reference(page)),
                ("MCID", Integer(mcid)),
            ])),
            Kid::Annotation { page, annotation } => {
                Object::Dictionary(LoDictionary::from_iter(vec![
                    ("Type", Name(b"OBJR".to_vec())),
                    ("Pg", Reference(page)),
                    ("Obj", Reference(annotation)),
                ]))
            }
        }
    }
}

/// The attribute dictionaries (`/A`) of `element`: `/Table` for the scope and spans, `/Layout`
/// for the box.
fn attributes(element: &StructElement) -> Vec<Object> {
    let mut out = Vec::new();
    let mut table = LoDictionary::new();
    if let Some(scope) = element.scope {
        table.set("Scope", Name(scope.name().as_bytes().to_vec()));
    }
    if let Some(rows) = element.row_span.filter(|&n| n > 1) {
        table.set("RowSpan", Integer(i64::from(rows)));
    }
    if let Some(cols) = element.col_span.filter(|&n| n > 1) {
        table.set("ColSpan", Integer(i64::from(cols)));
    }
    if !table.is_empty() {
        table.set("O", Name(b"Table".to_vec()));
        out.push(Object::Dictionary(table));
    }
    if let Some(bbox) = &element.bbox {
        let (llx, lly, urx, ury) = (
            bbox.x.0,
            bbox.y.0,
            bbox.x.0 + bbox.width.0,
            bbox.y.0 + bbox.height.0,
        );
        let finite = [llx, lly, urx, ury].iter().all(|v| v.is_finite());
        if finite {
            out.push(Object::Dictionary(LoDictionary::from_iter(vec![
                ("O", Name(b"Layout".to_vec())),
                (
                    "BBox",
                    Array(
                        [llx, lly, urx, ury]
                            .into_iter()
                            .map(|v| Real(f64::from(v)))
                            .collect(),
                    ),
                ),
            ])));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mm, PdfDocument, PdfPage, PdfSaveOptions};

    fn tree(roles: &[(StructRole, Option<usize>)]) -> StructureTree {
        let mut tree = StructureTree::default();
        for (role, parent) in roles {
            tree.add(StructElement::new(*role, parent.map(StructId)));
        }
        tree
    }

    fn mcids(ops: &[Op]) -> Vec<(String, i64)> {
        ops.iter()
            .filter_map(|op| match op {
                Op::BeginMarkedContentWithProperties {
                    tag,
                    properties: DictItem::Dict { map },
                } => match map.get("MCID") {
                    Some(DictItem::Int(n)) => Some((tag.clone(), *n)),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }

    /// Checks that text objects and marked-content sequences nest: `BT`/`ET` and `BDC`/`BMC`/
    /// `EMC` form one stack.
    fn assert_nested(ops: &[Op]) {
        let mut stack = Vec::new();
        for op in ops {
            match op {
                Op::StartTextSection => stack.push("BT"),
                Op::BeginMarkedContent { .. } | Op::BeginMarkedContentWithProperties { .. } => {
                    stack.push("MC")
                }
                Op::EndTextSection => assert_eq!(stack.pop(), Some("BT"), "{ops:?}"),
                Op::EndMarkedContent => assert_eq!(stack.pop(), Some("MC"), "{ops:?}"),
                _ => {}
            }
        }
        assert!(stack.is_empty(), "{ops:?}");
    }

    #[test]
    fn nested_elements_do_not_nest_marked_content() {
        let tree = tree(&[(StructRole::P, None), (StructRole::Link, Some(0))]);
        let ops = vec![
            Op::BeginStructElement { id: StructId(0) },
            Op::StartTextSection,
            Op::BeginStructElement { id: StructId(1) },
            Op::AddLineBreak,
            Op::EndStructElement,
            Op::AddLineBreak,
            Op::EndTextSection,
            Op::EndStructElement,
        ];
        let marked = mark_page(&tree, 0, &ops, &mut Vec::new());
        assert_eq!(
            mcids(&marked.ops),
            vec![("Link".to_string(), 0), ("P".to_string(), 1)]
        );
        assert_nested(&marked.ops);
        // No element sequence holds another.
        let mut depth = 0i32;
        for op in &marked.ops {
            match op {
                Op::BeginMarkedContentWithProperties { .. } => {
                    depth += 1;
                    assert_eq!(depth, 1);
                }
                Op::EndMarkedContent => depth -= 1,
                _ => {}
            }
        }
        assert_eq!(marked.mcids, vec![StructId(1), StructId(0)]);
    }

    #[test]
    fn element_content_stays_inside_text_objects_and_spans() {
        let tree = tree(&[(StructRole::P, None)]);
        let span = Op::BeginMarkedContentWithProperties {
            tag: "Span".to_string(),
            properties: DictItem::Dict {
                map: BTreeMap::from([(
                    "ActualText".to_string(),
                    DictItem::String {
                        data: b"x".to_vec(),
                        literal: true,
                    },
                )]),
            },
        };
        let ops = vec![
            Op::BeginStructElement { id: StructId(0) },
            Op::AddLineBreak,
            Op::StartTextSection,
            span,
            Op::AddLineBreak,
            Op::EndMarkedContent,
            Op::AddLineBreak,
            Op::EndTextSection,
            Op::BeginInlineImage,
            Op::BeginInlineImageData,
            Op::EndInlineImage,
            Op::EndStructElement,
        ];
        let marked = mark_page(&tree, 0, &ops, &mut Vec::new());
        assert_nested(&marked.ops);
        assert_eq!(mcids(&marked.ops).len(), 4);
        // BI, ID and EI stay together.
        let bi = marked
            .ops
            .iter()
            .position(|op| matches!(op, Op::BeginInlineImage))
            .unwrap();
        assert!(matches!(
            marked.ops.get(bi + 1),
            Some(Op::BeginInlineImageData)
        ));
        assert!(matches!(marked.ops.get(bi + 2), Some(Op::EndInlineImage)));
    }

    #[test]
    fn artifacts_unknown_ids_and_stray_ends() {
        let tree = tree(&[(StructRole::P, None)]);
        let ops = vec![
            Op::EndStructElement,
            Op::BeginArtifact,
            Op::AddLineBreak,
            Op::EndArtifact,
            Op::BeginStructElement { id: StructId(7) },
            Op::AddLineBreak,
            Op::EndStructElement,
            Op::BeginStructElement { id: StructId(0) },
            Op::AddLineBreak,
        ];
        let mut warnings = Vec::new();
        let marked = mark_page(&tree, 0, &ops, &mut warnings);
        assert_eq!(warnings.len(), 1);
        assert!(
            matches!(marked.ops.first(), Some(Op::BeginMarkedContent { tag }) if tag == "Artifact")
        );
        assert_eq!(mcids(&marked.ops), vec![("P".to_string(), 0)]);
        // The element that is not ended is closed at the end of the page.
        assert!(matches!(marked.ops.last(), Some(Op::EndMarkedContent)));
    }

    #[test]
    fn a_tagged_document_has_a_structure_tree() {
        let mut doc = PdfDocument::new("Tagged");
        doc.structure = tree(&[
            (StructRole::Document, None),
            (StructRole::H1, Some(0)),
            (StructRole::P, Some(0)),
            // A cycle: written below the root.
            (StructRole::Div, Some(4)),
            (StructRole::Div, Some(3)),
        ]);
        doc.structure.lang = Some("en".to_string());
        doc.structure.pdf_ua = true;
        doc.pages.push(PdfPage::new(
            Mm(100.0),
            Mm(100.0),
            vec![
                Op::BeginStructElement { id: StructId(2) },
                Op::AddLineBreak,
                Op::EndStructElement,
                Op::BeginStructElement { id: StructId(1) },
                Op::AddLineBreak,
                Op::EndStructElement,
            ],
        ));
        let mut warnings = Vec::new();
        let bytes = doc.save(
            &PdfSaveOptions {
                optimize: false,
                ..Default::default()
            },
            &mut warnings,
        );
        let parsed = lopdf::Document::load_mem(&bytes).expect("the file loads");
        let catalog = parsed.catalog().expect("catalog");
        assert!(catalog.has(b"StructTreeRoot"));
        assert!(catalog.has(b"MarkInfo"));
        assert!(catalog.has(b"Lang"));
        assert!(catalog.has(b"ViewerPreferences"));
        // The kids of the document element: the P first, as its content comes first.
        let root = parsed
            .get_dictionary(
                catalog
                    .get(b"StructTreeRoot")
                    .and_then(Object::as_reference)
                    .expect("root"),
            )
            .expect("root dictionary");
        let roots = root
            .get(b"K")
            .and_then(Object::as_array)
            .expect("root kids");
        assert_eq!(
            roots.len(),
            2,
            "the document and the cycle cut at one element"
        );
        let document = parsed
            .get_dictionary(
                roots
                    .first()
                    .and_then(|r| r.as_reference().ok())
                    .expect("document"),
            )
            .expect("document element");
        let kids = document.get(b"K").and_then(Object::as_array).expect("kids");
        let roles: Vec<Vec<u8>> = kids
            .iter()
            .filter_map(|k| parsed.get_dictionary(k.as_reference().ok()?).ok())
            .filter_map(|d| {
                d.get(b"S")
                    .and_then(Object::as_name)
                    .ok()
                    .map(<[u8]>::to_vec)
            })
            .collect();
        assert_eq!(roles, vec![b"P".to_vec(), b"H1".to_vec()]);
        assert!(warnings.iter().any(|w| w.msg.contains("own ancestor")));
    }

    #[test]
    fn all_contains_every_standard_role() {
        use StructRole::*;
        let expected = [
            Document, Part, Art, Sect, Div, BlockQuote, Caption, TOC, TOCI, Index, NonStruct,
            Private, P, H, H1, H2, H3, H4, H5, H6, L, LI, Lbl, LBody, Table, TR, TH, TD, THead,
            TBody, TFoot, Span, Quote, Note, Reference, BibEntry, Code, Link, Annot, Ruby, RB,
            RT, RP, Warichu, WT, WP, Figure, Formula, Form,
        ];
        assert_eq!(StructRole::ALL, &expected);
        // Adding an enum variant makes this match fail to compile until it is covered here.
        for &role in StructRole::ALL {
            match role {
                Document | Part | Art | Sect | Div | BlockQuote | Caption | TOC | TOCI
                | Index | NonStruct | Private | P | H | H1 | H2 | H3 | H4 | H5 | H6 | L | LI
                | Lbl | LBody | Table | TR | TH | TD | THead | TBody | TFoot | Span | Quote
                | Note | Reference | BibEntry | Code | Link | Annot | Ruby | RB | RT | RP
                | Warichu | WT | WP | Figure | Formula | Form => {}
            }
        }
    }
}
