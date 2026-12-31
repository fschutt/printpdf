//! Walking a `StyledDom` from parents to children.

use azul_core::{id::NodeId, styled_dom::StyledDom};

/// Visits every node of `dom` after its parent, passing the node and the index of its parent.
pub(crate) fn for_each_node_top_down(
    dom: &StyledDom,
    mut visit: impl FnMut(NodeId, Option<usize>),
) {
    let hierarchy = dom.node_hierarchy.as_container();
    let count = dom.node_data.len();
    let parent_of = |n: NodeId| hierarchy.get(n).and_then(|h| h.parent_id());
    let mut done = vec![false; count];
    for start in 0..count {
        let mut chain = Vec::new();
        let mut node = Some(NodeId::new(start));
        while let Some(n) = node {
            if done.get(n.index()).copied().unwrap_or(true) {
                break;
            }
            chain.push(n);
            node = parent_of(n);
        }
        for n in chain.into_iter().rev() {
            visit(n, parent_of(n).map(|p| p.index()));
            if let Some(slot) = done.get_mut(n.index()) {
                *slot = true;
            }
        }
    }
}
