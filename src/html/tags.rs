//! The structure tree (tagged PDF) of an HTML document, read from its DOM.
//!
//! Every element that has a meaning in a PDF structure tree gets an element: `<body>` is the
//! `Document`, `<p>` a `P`, `<h1>` an `H1`, `<ul>` an `L` with an `LI` and an `LBody` for each
//! `<li>`, `<table>` a `Table` with its rows and cells, `<img>` a `Figure` with the `alt` text,
//! `<a href>` a `Link`. Other elements (`<span>`, `<em>`, text) belong to the element around
//! them.
//!
//! The pages say which content belongs where: each item of a display list names the DOM node
//! it was drawn for (`node_mapping`). A text block is tagged as a whole with the element of its
//! node, so the text of a link stays in its paragraph, and the `Link` element holds the link
//! annotation. Backgrounds, borders, shadows, text decorations, the header and footer text and
//! images with `alt=""` are artifacts.

use azul_core::{
    dom::{AttributeType, NodeType},
    id::NodeId,
    styled_dom::StyledDom,
};
use azul_layout::{
    solver3::display_list::DisplayListItem,
    text3::cache::{ShapedItem, UnifiedLayout},
};

use crate::{
    structure::{StructElement, StructId, StructRole, StructureTree, TableScope},
    Op, PdfPage, PdfWarnMsg,
};

/// What a display list item is in the structure tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tag {
    Element(StructId),
    Artifact,
}

impl Tag {
    pub(crate) fn begin(self) -> Op {
        match self {
            Tag::Element(id) => Op::BeginStructElement { id },
            Tag::Artifact => Op::BeginArtifact,
        }
    }

    pub(crate) fn end(self) -> Op {
        match self {
            Tag::Element(_) => Op::EndStructElement,
            Tag::Artifact => Op::EndArtifact,
        }
    }
}

/// The elements of the DOM nodes, worked out once per document.
pub(crate) struct DocumentTags {
    /// For each node: the element its content belongs to.
    element_of: Vec<Option<StructId>>,
    /// For each element: whether it is a figure (an `<img>` or `<svg>`), whose drawings are
    /// content and not artifacts.
    figure: Vec<bool>,
}

impl DocumentTags {
    /// Adds the elements of `dom` to `tree` and sets its language from `<html lang>`.
    pub(crate) fn new(dom: &StyledDom, tree: &mut StructureTree, warnings: &mut Vec<PdfWarnMsg>) -> Self {
        let nodes = dom.node_data.as_container();
        let hierarchy = dom.node_hierarchy.as_container();
        let count = dom.node_data.len();
        let parent_of = |n: NodeId| hierarchy.get(n).and_then(|h| h.parent_id());
        let node_type = |n: NodeId| nodes.get(n).map(|d| d.get_node_type());
        let attributes = |n: NodeId| nodes.get(n).map(|d| d.attributes().as_slice()).unwrap_or(&[]);

        // The rows that have a data cell: a header cell without `scope` in such a row is the
        // header of its row, otherwise of its column.
        let mut row_has_data = vec![false; count];
        for i in 0..count {
            let n = NodeId::new(i);
            if matches!(node_type(n), Some(NodeType::Td)) {
                if let Some(slot) = parent_of(n).and_then(|p| row_has_data.get_mut(p.index())) {
                    *slot = true;
                }
            }
        }

        let mut element_of: Vec<Option<StructId>> = vec![None; count];
        // Inside `<head>` (nothing there is drawn) or inside a `<thead>`.
        let mut in_head = vec![false; count];
        let mut in_thead = vec![false; count];
        // The language of each node (its own `lang`, else the one of its parent), and the one
        // the structure tree gives it (the language of its element, or of the document).
        let mut lang_of: Vec<Option<String>> = vec![None; count];
        let mut said_of: Vec<Option<String>> = vec![None; count];
        let mut done = vec![false; count];
        let mut figure: Vec<bool> = Vec::new();

        for start in 0..count {
            // The ancestors of `start` not worked out yet, innermost first.
            let mut chain = Vec::new();
            let mut node = Some(NodeId::new(start));
            while let Some(n) = node {
                if done.get(n.index()).copied().unwrap_or(true) {
                    break;
                }
                chain.push(n);
                node = parent_of(n);
            }
            // Outermost first, so the element of every parent exists before its children.
            for n in chain.into_iter().rev() {
                let i = n.index();
                let parent = parent_of(n).map(|p| p.index());
                let around = parent.and_then(|p| element_of.get(p).copied().flatten());
                let kind = node_type(n);
                let head = matches!(kind, Some(NodeType::Head))
                    || parent.is_some_and(|p| in_head.get(p).copied().unwrap_or(false));
                let thead = match kind {
                    Some(NodeType::THead) => true,
                    Some(NodeType::Table) => false,
                    _ => parent.is_some_and(|p| in_thead.get(p).copied().unwrap_or(false)),
                };
                let attrs = attributes(n);
                let own_lang = attrs.iter().find_map(|a| match a {
                    AttributeType::Lang(l) if !l.as_str().trim().is_empty() => {
                        Some(l.as_str().trim().to_string())
                    }
                    _ => None,
                });
                let language = own_lang
                    .clone()
                    .or_else(|| parent.and_then(|p| lang_of.get(p).cloned().flatten()));
                let said = parent.and_then(|p| said_of.get(p).cloned().flatten());
                // A new element says its language when it differs from the one it would be
                // read in: the language of the element around it, or of the document.
                let lang = language.clone().filter(|l| Some(l) != said.as_ref());

                let mut element = around;
                if !head {
                    let mut add = |tree: &mut StructureTree, mut e: StructElement| {
                        if e.lang.is_none() {
                            e.lang.clone_from(&lang);
                        }
                        let is_figure = e.role == StructRole::Figure;
                        let id = tree.add(e);
                        if figure.len() <= id.0 {
                            figure.resize(id.0.saturating_add(1), false);
                        }
                        if let Some(f) = figure.get_mut(id.0) {
                            *f = is_figure;
                        }
                        id
                    };
                    match kind {
                        Some(NodeType::Html) => tree.lang.clone_from(&own_lang),
                        Some(NodeType::Li | NodeType::MenuItem) => {
                            let item = add(tree, StructElement::new(StructRole::LI, around));
                            element = Some(add(tree, StructElement::new(StructRole::LBody, Some(item))));
                        }
                        Some(NodeType::Th) => {
                            let scope = attrs
                                .iter()
                                .find_map(|a| match a {
                                    AttributeType::Scope(s) => scope_of(s.as_str()),
                                    _ => None,
                                })
                                .unwrap_or(
                                    if thead
                                        || !parent
                                            .and_then(|p| row_has_data.get(p).copied())
                                            .unwrap_or(false)
                                    {
                                        TableScope::Column
                                    } else {
                                        TableScope::Row
                                    },
                                );
                            let mut cell = StructElement::new(StructRole::TH, around);
                            cell.scope = Some(scope);
                            spans(&mut cell, attrs);
                            element = Some(add(tree, cell));
                        }
                        Some(NodeType::Td) => {
                            let mut cell = StructElement::new(StructRole::TD, around);
                            spans(&mut cell, attrs);
                            element = Some(add(tree, cell));
                        }
                        Some(NodeType::A) => {
                            let has_href = attrs.iter().any(|a| {
                                matches!(a, AttributeType::Href(h) if !h.as_str().trim().is_empty())
                            });
                            if has_href {
                                element = Some(add(tree, StructElement::new(StructRole::Link, around)));
                            }
                        }
                        Some(NodeType::Image(_)) => match text_attribute(attrs, Attr::Alt) {
                            // `alt=""`: the picture is decoration.
                            Some(alt) if alt.is_empty() => {}
                            Some(alt) => {
                                element = Some(add(
                                    tree,
                                    StructElement::new(StructRole::Figure, around).with_alt(alt),
                                ));
                            }
                            None => {
                                warnings.push(PdfWarnMsg::warning(
                                    0,
                                    0,
                                    "an <img> has no alt attribute: its figure has no alternative \
                                     text"
                                        .to_string(),
                                ));
                                element = Some(add(tree, StructElement::new(StructRole::Figure, around)));
                            }
                        },
                        Some(NodeType::Svg) => {
                            let mut e = StructElement::new(StructRole::Figure, around);
                            e.alt = text_attribute(attrs, Attr::AriaLabel)
                                .or_else(|| text_attribute(attrs, Attr::Title))
                                .filter(|t| !t.is_empty());
                            element = Some(add(tree, e));
                        }
                        Some(other) => {
                            if let Some(role) = role_of(other) {
                                element = Some(add(tree, StructElement::new(role, around)));
                            }
                        }
                        None => {}
                    }
                }
                if let Some(slot) = element_of.get_mut(i) {
                    *slot = if head { None } else { element };
                }
                let said = if matches!(kind, Some(NodeType::Html)) || element != around {
                    language.clone()
                } else {
                    said
                };
                if let Some(slot) = said_of.get_mut(i) {
                    *slot = said;
                }
                if let Some(slot) = lang_of.get_mut(i) {
                    *slot = language;
                }
                if let Some(slot) = in_head.get_mut(i) {
                    *slot = head;
                }
                if let Some(slot) = in_thead.get_mut(i) {
                    *slot = thead;
                }
                if let Some(slot) = done.get_mut(i) {
                    *slot = true;
                }
            }
        }
        Self { element_of, figure }
    }

    /// The element of a node.
    pub(crate) fn element(&self, node: NodeId) -> Option<StructId> {
        self.element_of.get(node.index()).copied().flatten()
    }

    fn is_figure(&self, id: StructId) -> bool {
        self.figure.get(id.0).copied().unwrap_or(false)
    }

    /// What `item`, drawn for `node`, is in the structure tree. `None` for an item that draws
    /// nothing itself (a clip, an opacity scope).
    pub(crate) fn tag(&self, item: &DisplayListItem, node: Option<NodeId>) -> Option<Tag> {
        let element = node.and_then(|n| self.element(n));
        match item {
            DisplayListItem::TextLayout { layout, .. } => {
                // A text block of an anonymous box has no node: its text names the nodes.
                let element = element.or_else(|| {
                    layout
                        .downcast_ref::<UnifiedLayout>()?
                        .items
                        .iter()
                        .find_map(|item| match &item.item {
                            ShapedItem::Cluster(c) => c.source_node_id.and_then(|n| self.element(n)),
                            _ => None,
                        })
                });
                Some(element.map_or(Tag::Artifact, Tag::Element))
            }
            // The text of the header and the footer.
            DisplayListItem::Text { .. }
            | DisplayListItem::Rect { .. }
            | DisplayListItem::Border { .. }
            | DisplayListItem::Underline { .. }
            | DisplayListItem::Strikethrough { .. }
            | DisplayListItem::Overline { .. }
            | DisplayListItem::Image { .. }
            | DisplayListItem::StrokedPath { .. }
            | DisplayListItem::LinearGradient { .. }
            | DisplayListItem::RadialGradient { .. }
            | DisplayListItem::ConicGradient { .. }
            | DisplayListItem::BoxShadow { .. } => Some(match element {
                Some(id) if self.is_figure(id) && !matches!(item, DisplayListItem::Text { .. }) => {
                    Tag::Element(id)
                }
                _ => Tag::Artifact,
            }),
            _ => None,
        }
    }
}

/// The role of an element that maps to one structure element.
fn role_of(kind: &NodeType) -> Option<StructRole> {
    Some(match kind {
        NodeType::Body => StructRole::Document,
        NodeType::Div
        | NodeType::Main
        | NodeType::Nav
        | NodeType::Aside
        | NodeType::Header
        | NodeType::Footer
        | NodeType::Address
        | NodeType::Details
        | NodeType::Dialog
        | NodeType::Form
        | NodeType::FieldSet
        | NodeType::Figure
        | NodeType::Dl => StructRole::Div,
        NodeType::Section => StructRole::Sect,
        NodeType::Article => StructRole::Art,
        NodeType::P
        | NodeType::Pre
        | NodeType::Summary
        | NodeType::Legend
        | NodeType::Dt
        | NodeType::Dd => StructRole::P,
        NodeType::H1 => StructRole::H1,
        NodeType::H2 => StructRole::H2,
        NodeType::H3 => StructRole::H3,
        NodeType::H4 => StructRole::H4,
        NodeType::H5 => StructRole::H5,
        NodeType::H6 => StructRole::H6,
        NodeType::BlockQuote => StructRole::BlockQuote,
        NodeType::Ul | NodeType::Ol | NodeType::Menu | NodeType::Dir => StructRole::L,
        NodeType::Table => StructRole::Table,
        NodeType::Caption | NodeType::FigCaption => StructRole::Caption,
        NodeType::THead => StructRole::THead,
        NodeType::TBody => StructRole::TBody,
        NodeType::TFoot => StructRole::TFoot,
        NodeType::Tr => StructRole::TR,
        _ => return None,
    })
}

/// The `scope` of a header cell.
fn scope_of(value: &str) -> Option<TableScope> {
    match value.trim().to_ascii_lowercase().as_str() {
        "row" | "rowgroup" => Some(TableScope::Row),
        "col" | "colgroup" => Some(TableScope::Column),
        _ => None,
    }
}

/// `colspan` and `rowspan` of a cell, when more than one.
fn spans(cell: &mut StructElement, attrs: &[AttributeType]) {
    for a in attrs {
        match a {
            AttributeType::ColSpan(n) if *n > 1 => cell.col_span = u32::try_from(*n).ok(),
            AttributeType::RowSpan(n) if *n > 1 => cell.row_span = u32::try_from(*n).ok(),
            _ => {}
        }
    }
}

#[derive(Clone, Copy)]
enum Attr {
    Alt,
    AriaLabel,
    Title,
}

/// A text attribute, trimmed.
fn text_attribute(attrs: &[AttributeType], which: Attr) -> Option<String> {
    attrs.iter().find_map(|a| {
        let text = match (which, a) {
            (Attr::Alt, AttributeType::Alt(t))
            | (Attr::AriaLabel, AttributeType::AriaLabel(t))
            | (Attr::Title, AttributeType::Title(t)) => t,
            _ => return None,
        };
        Some(text.as_str().trim().to_string())
    })
}

/// Removes the elements that have no content on any page and none in their descendants, and
/// renumbers the elements in the structure ops of `pages`. The rows and cells of a table that
/// has content stay, so its rows keep their columns. A begin op followed by its end op, as
/// around a link annotation that was removed, is removed first.
pub(crate) fn prune(tree: &mut StructureTree, pages: &mut [PdfPage]) {
    for page in pages.iter_mut() {
        let ops = std::mem::take(&mut page.ops);
        for op in ops {
            let empty = match (page.ops.last(), &op) {
                (Some(Op::BeginStructElement { .. }), Op::EndStructElement)
                | (Some(Op::BeginArtifact), Op::EndArtifact) => true,
                _ => false,
            };
            if empty {
                page.ops.pop();
            } else {
                page.ops.push(op);
            }
        }
    }
    let n = tree.elements.len();
    let mut keep = vec![false; n];
    let mark = |keep: &mut Vec<bool>, start: usize| {
        let mut current = Some(start);
        // At most `n` steps: the parents may form a cycle.
        for _ in 0..n {
            let Some(c) = current else { break };
            match keep.get_mut(c) {
                Some(k) if !*k => *k = true,
                _ => break,
            }
            current = tree.elements.get(c).and_then(|e| e.parent).map(|p| p.0);
        }
    };
    for page in pages.iter() {
        for op in &page.ops {
            if let Op::BeginStructElement { id } = op {
                mark(&mut keep, id.0);
            }
        }
    }
    // The parts of a kept table.
    let table_part = |role: StructRole| {
        matches!(
            role,
            StructRole::THead
                | StructRole::TBody
                | StructRole::TFoot
                | StructRole::TR
                | StructRole::TH
                | StructRole::TD
        )
    };
    for i in 0..n {
        let Some(e) = tree.elements.get(i) else { continue };
        if !table_part(e.role) || keep.get(i).copied().unwrap_or(true) {
            continue;
        }
        // The nearest ancestor that is a table, and whether it is kept.
        let mut current = e.parent;
        let mut table_kept = false;
        for _ in 0..n {
            let Some(c) = current else { break };
            match tree.elements.get(c.0) {
                Some(p) if p.role == StructRole::Table => {
                    table_kept = keep.get(c.0).copied().unwrap_or(false);
                    break;
                }
                Some(p) if table_part(p.role) => current = p.parent,
                _ => break,
            }
        }
        if table_kept {
            mark(&mut keep, i);
        }
    }

    let mut new_id = vec![None; n];
    let mut kept = Vec::new();
    for (i, e) in tree.elements.drain(..).enumerate() {
        if keep.get(i).copied().unwrap_or(false) {
            if let Some(slot) = new_id.get_mut(i) {
                *slot = Some(StructId(kept.len()));
            }
            kept.push(e);
        }
    }
    for e in &mut kept {
        e.parent = e.parent.and_then(|p| new_id.get(p.0).copied().flatten());
    }
    tree.elements = kept;
    for page in pages.iter_mut() {
        for op in &mut page.ops {
            if let Op::BeginStructElement { id } = op {
                if let Some(new) = new_id.get(id.0).copied().flatten() {
                    *id = new;
                }
            }
        }
    }
}
