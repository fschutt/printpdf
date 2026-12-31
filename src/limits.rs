//! Safety limits shared by the reader, writer, renderer and preflight.
//!
//! Hostile input and runaway input can both exhaust memory; these bounds keep one document or
//! one generated artifact within a predictable budget. Each bound is named for the data it
//! limits even when two bounds currently have the same value.

const MIB: usize = 1024 * 1024;

/// Most bytes one stream of the input document may decode to. A few kilobytes of Flate data can
/// stand for gigabytes, so every stream that is decoded here is bounded.
pub(crate) const MAX_STREAM_BYTES: usize = 256 * MIB;

/// Most objects that inlining references into the preserved XObjects of one document may copy.
pub(crate) const MAX_INLINED_NODES: usize = 2_000_000;

/// Most bytes of nested streams and strings that the same inlining may copy for one document.
pub(crate) const MAX_INLINED_BYTES: usize = 256 * MIB;

/// Most forms that are read from one document; the others stay as they are.
pub(crate) const MAX_FORMS: usize = 100_000;

/// Most bytes of decoded content that the forms of one document are read from.
pub(crate) const MAX_FORM_CONTENT_BYTES: usize = 256 * MIB;

/// Most ops a consumer walks through inside forms for one page.
pub(crate) const MAX_FORM_OPS: usize = 2_000_000;

/// Most patterns that are read from one document; the others are skipped.
pub(crate) const MAX_PATTERNS: usize = 100_000;

/// Most bytes of decoded content that the patterns of one document are read from.
pub(crate) const MAX_PATTERN_CONTENT_BYTES: usize = 256 * MIB;

/// Most entries of a `/ColorSpace` category that are looked at for pattern color spaces.
pub(crate) const MAX_COLOR_SPACES: usize = 100_000;

/// Most decoded bytes of one content stream that the standards scan reads.
pub(crate) const MAX_STANDARD_CONTENT_BYTES: usize = 256 * MIB;

/// Most object nesting that the standards scan follows.
pub(crate) const MAX_STANDARD_SCAN_DEPTH: usize = 32;

/// Most SVG bytes that one page is rendered to. Every `Do` writes the whole image again as a
/// data URL, so a page that draws one image many times would grow without a bound.
pub(crate) const MAX_SVG_BYTES: usize = 256 * MIB;

/// Most that `ExternalStream::decompressed_content` inflates a stream to: a few bytes of zlib
/// can expand to gigabytes.
pub(crate) const MAX_DECODED_STREAM_BYTES: usize = 256 * MIB;

/// Most bytes that the preflight decodes from one stream.
pub(crate) const MAX_PREFLIGHT_STREAM_BYTES: usize = 64 * MIB;

/// Most annotations whose appearance streams or structure entries are checked per page.
pub(crate) const MAX_ANNOTATIONS_PER_PAGE: usize = 10_000;

/// Most indirect references followed while resolving one object.
pub(crate) const MAX_REFERENCE_HOPS: usize = 32;

/// Deepest name tree that is walked.
pub(crate) const MAX_NAME_TREE_DEPTH: usize = 32;

/// Deepest XML or structure-tree nesting that the preflight follows.
pub(crate) const MAX_NESTING_DEPTH: usize = 256;
