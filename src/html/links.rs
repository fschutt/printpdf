//! The links of an HTML document, found in the text of its pages.
//!
//! azul's paged display list has no item for a link. Every page holds its text as
//! `TextLayout` items, and every cluster of that text names the DOM node it was shaped from
//! (`source_node_id`). A cluster whose node is inside an `<a href>` is part of that link, and
//! the clusters of one link on one line of one text block make one area. The `href` and the
//! `id`s are read here, from the document's own DOM: the display list carries no copy of them.
//!
//! - An area is the union of the boxes of its clusters (and of its inline images), each as
//!   wide as its advance and as tall as its line box.
//! - A link that a page break cuts has areas on both pages, because each page holds the lines
//!   of the text that landed on it.
//! - An element that some `<a href="#id">` points at begins where the first line of its text
//!   on its first page begins. An element with no text in it is not found.

use std::collections::{BTreeMap, BTreeSet};

use azul_core::{
    dom::{AttributeType, NodeType},
    geom::{LogicalPosition, LogicalRect, LogicalSize},
    id::NodeId,
    styled_dom::StyledDom,
};
use azul_layout::{
    solver3::display_list::{DisplayList, DisplayListItem},
    text3::cache::{ImageSource, InlineContent, ShapedItem, UnifiedLayout},
};

/// What the DOM says about links, worked out once per document.
pub(crate) struct DocumentLinks {
    /// For each node: the `href` (an index into `hrefs`) of the nearest `<a>` with a non-empty
    /// `href` that holds it or is it.
    link_of: Vec<Option<u32>>,
    /// The links, in the order of their `<a>`.
    hrefs: Vec<Link>,
    /// For each node: the innermost element that holds it or is it and has an `id` that a link
    /// points at, as an index into `targets`.
    target_of: Vec<Option<u32>>,
    /// Each targeted `id`, with the next targeted element around it.
    targets: Vec<(String, Option<u32>)>,
}

/// One `<a href>`.
#[derive(Debug, Clone)]
pub(crate) struct Link {
    /// The `href` as written, trimmed.
    pub href: String,
    /// The `<a>`.
    pub node: NodeId,
    /// What the link says, for readers that do not see the page: its `title`, else its text
    /// (with the `alt` text of its images), else the `href`.
    pub description: String,
}

/// The links of one page, in CSS px on the page.
#[derive(Debug, Default)]
pub(crate) struct PageLinks {
    /// The areas of links and their link, in the order they begin.
    pub areas: Vec<(LogicalRect, Link)>,
    /// Where each targeted `id` that has text on this page begins: the left and the top edge
    /// of its first line on the page.
    pub targets: Vec<(String, LogicalPosition)>,
}

impl DocumentLinks {
    pub(crate) fn new(dom: &StyledDom) -> Self {
        let nodes = dom.node_data.as_container();
        let hierarchy = dom.node_hierarchy.as_container();
        let count = dom.node_data.len();

        let href_of = |n: NodeId| -> Option<String> {
            let data = nodes.get(n)?;
            if !matches!(data.get_node_type(), NodeType::A) {
                return None;
            }
            data.attributes().iter().find_map(|a| match a {
                AttributeType::Href(h) if !h.as_str().trim().is_empty() => {
                    Some(h.as_str().trim().to_string())
                }
                _ => None,
            })
        };

        // The ids that some `<a href="#id">` points at. Only those are targets.
        let linked: BTreeSet<String> = (0..count)
            .filter_map(|i| href_of(NodeId::new(i)))
            .filter_map(|h| h.strip_prefix('#').map(str::to_string))
            .filter(|id| !id.is_empty())
            .collect();

        let parent_of = |n: NodeId| hierarchy.get(n).and_then(|h| h.parent_id());
        let mut hrefs = Vec::new();
        let mut targets: Vec<(String, Option<u32>)> = Vec::new();
        let mut link_of: Vec<Option<u32>> = vec![None; count];
        let mut target_of: Vec<Option<u32>> = vec![None; count];
        let mut done = vec![false; count];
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
            // Outermost first, so every parent is done before its children.
            for n in chain.into_iter().rev() {
                let parent = parent_of(n).map(|p| p.index());
                let link = match href_of(n) {
                    Some(href) => {
                        hrefs.push(Link { href, node: n, description: String::new() });
                        Some((hrefs.len() - 1) as u32)
                    }
                    None => parent.and_then(|p| link_of.get(p).copied().flatten()),
                };
                let mut target = parent.and_then(|p| target_of.get(p).copied().flatten());
                if let Some(data) = nodes.get(n).filter(|_| !linked.is_empty()) {
                    for id in data.attributes().iter().filter_map(AttributeType::as_id) {
                        if linked.contains(id) {
                            targets.push((id.to_string(), target));
                            target = Some((targets.len() - 1) as u32);
                        }
                    }
                }
                if let Some(slot) = link_of.get_mut(n.index()) {
                    *slot = link;
                }
                if let Some(slot) = target_of.get_mut(n.index()) {
                    *slot = target;
                }
                if let Some(slot) = done.get_mut(n.index()) {
                    *slot = true;
                }
            }
        }
        // The text of each link, in the order of the nodes.
        let mut texts = vec![String::new(); hrefs.len()];
        for (i, link) in link_of.iter().enumerate() {
            let Some(l) = *link else { continue };
            let Some(text) = texts.get_mut(l as usize) else { continue };
            let Some(data) = nodes.get(NodeId::new(i)) else { continue };
            match data.get_node_type() {
                NodeType::Text(t) => text.push_str(t.as_str()),
                NodeType::Image(_) => {
                    for a in data.attributes().iter() {
                        if let AttributeType::Alt(alt) = a {
                            text.push(' ');
                            text.push_str(alt.as_str());
                        }
                    }
                }
                _ => {}
            }
        }
        for (link, text) in hrefs.iter_mut().zip(texts) {
            let title = nodes.get(link.node).and_then(|data| {
                data.attributes().iter().find_map(|a| match a {
                    AttributeType::Title(t) => Some(collapse(t.as_str())),
                    _ => None,
                })
            });
            link.description = [title.unwrap_or_default(), collapse(&text)]
                .into_iter()
                .find(|d| !d.is_empty())
                .unwrap_or_else(|| link.href.clone());
        }
        Self { link_of, hrefs, target_of, targets }
    }

    /// The link areas and the beginnings of the targets on a page.
    pub(crate) fn on_page(&self, page: &DisplayList) -> PageLinks {
        let mut found = PageLinks::default();
        if self.hrefs.is_empty() {
            return found;
        }
        // (href, text block, line) -> index into `found.areas`.
        let mut area_of: BTreeMap<(u32, usize, usize), usize> = BTreeMap::new();
        let mut target_at: BTreeMap<u32, LogicalPosition> = BTreeMap::new();

        let layouts = page.items.iter().filter_map(|item| match item {
            DisplayListItem::TextLayout { layout, bounds, .. } => layout
                .downcast_ref::<UnifiedLayout>()
                .map(|layout| (layout, bounds.inner().origin)),
            _ => None,
        });
        for (block, (layout, origin)) in layouts.enumerate() {
            for item in &layout.items {
                let node = match &item.item {
                    ShapedItem::Cluster(c) => c.source_node_id,
                    ShapedItem::Object { content, .. } => object_node(content),
                    _ => None,
                };
                let Some(node) = node.map(|n| n.index()) else {
                    continue;
                };
                let link = self.link_of.get(node).copied().flatten();
                let target = self.target_of.get(node).copied().flatten();
                if link.is_none() && target.is_none() {
                    continue;
                }
                let size = item.item.bounds();
                let rect = LogicalRect::new(
                    LogicalPosition::new(origin.x + item.position.x, origin.y + item.position.y),
                    LogicalSize::new(size.width.max(0.0), size.height.max(0.0)),
                );
                if !(rect.origin.x.is_finite() && rect.origin.y.is_finite()) {
                    continue;
                }
                if let Some(link) = link {
                    let key = (link, block, item.line_index);
                    match area_of.get(&key).and_then(|&i| found.areas.get_mut(i)) {
                        Some(area) => area.0 = union(area.0, rect),
                        None => {
                            if let Some(link) = self.hrefs.get(link as usize) {
                                area_of.insert(key, found.areas.len());
                                found.areas.push((rect, link.clone()));
                            }
                        }
                    }
                }
                // This element and every targeted element around it begin at the topmost,
                // then leftmost, of their clusters on the page.
                let mut target = target;
                while let Some(t) = target {
                    let at = target_at.entry(t).or_insert(rect.origin);
                    if (rect.origin.y, rect.origin.x) < (at.y, at.x) {
                        *at = rect.origin;
                    }
                    target = self.targets.get(t as usize).and_then(|t| t.1);
                }
            }
        }

        found.areas.retain(|(rect, _)| rect.size.width > 0.0 && rect.size.height > 0.0);
        // The text of a box inside a link (an `inline-block` in an `<a>`) is a layout of its
        // own, inside the box that its parent's layout holds: one area for the link there.
        let areas = std::mem::take(&mut found.areas);
        for (i, (rect, link)) in areas.iter().enumerate() {
            let inside_another = areas.iter().enumerate().any(|(j, (outer, other))| {
                j != i
                    && other.href == link.href
                    && contains(outer, rect)
                    && (!contains(rect, outer) || j < i)
            });
            if !inside_another {
                found.areas.push((*rect, link.clone()));
            }
        }
        found.targets = target_at
            .into_iter()
            .filter_map(|(t, at)| Some((self.targets.get(t as usize)?.0.clone(), at)))
            .collect();
        found
    }
}

/// `text` with each run of white space as one space, trimmed.
fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The DOM node of an inline object: the `<img>` of an image, the element of a shape.
fn object_node(content: &InlineContent) -> Option<NodeId> {
    match content {
        InlineContent::Image(image) => match &image.source {
            ImageSource::Node(node) => Some(*node),
            _ => None,
        },
        InlineContent::Shape(shape) => shape.source_node_id,
        _ => None,
    }
}

fn union(a: LogicalRect, b: LogicalRect) -> LogicalRect {
    let x0 = a.origin.x.min(b.origin.x);
    let y0 = a.origin.y.min(b.origin.y);
    let x1 = (a.origin.x + a.size.width).max(b.origin.x + b.size.width);
    let y1 = (a.origin.y + a.size.height).max(b.origin.y + b.size.height);
    LogicalRect::new(LogicalPosition::new(x0, y0), LogicalSize::new(x1 - x0, y1 - y0))
}

/// Whether `outer` holds all of `inner`, give or take the rounding of a coordinate.
fn contains(outer: &LogicalRect, inner: &LogicalRect) -> bool {
    const EPS: f32 = 0.01;
    inner.origin.x >= outer.origin.x - EPS
        && inner.origin.y >= outer.origin.y - EPS
        && inner.origin.x + inner.size.width <= outer.origin.x + outer.size.width + EPS
        && inner.origin.y + inner.size.height <= outer.origin.y + outer.size.height + EPS
}
