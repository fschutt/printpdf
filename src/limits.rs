//! Safety limits shared by the reader, writer, renderer and preflight.
//!
//! Hostile input and runaway input can both exhaust memory; these bounds keep one document or
//! one generated artifact within a predictable budget.

/// Most bytes of one decoded stream or generated output (256 MiB).
pub(crate) const MAX_STREAM_BYTES: usize = 256 * 1024 * 1024;

/// Most objects, content nodes or form ops a single document or page may expand to (2,000,000).
pub(crate) const MAX_EXPANDED_ITEMS: usize = 2_000_000;

/// Most forms, patterns, color spaces or pages read from one document (100,000).
pub(crate) const MAX_DOCUMENT_ITEMS: usize = 100_000;

/// Most annotations whose appearance streams or structure entries are checked per page.
pub(crate) const MAX_ANNOTATIONS_PER_PAGE: usize = 10_000;

/// Most indirect references followed while resolving one object.
pub(crate) const MAX_REFERENCE_HOPS: usize = 32;

/// Deepest name tree that is walked.
pub(crate) const MAX_NAME_TREE_DEPTH: usize = 32;

/// Deepest object nesting that a writer scan follows.
pub(crate) const MAX_OBJECT_DEPTH: usize = 32;

/// Deepest XML or structure-tree nesting that the preflight follows.
pub(crate) const MAX_NESTING_DEPTH: usize = 256;
