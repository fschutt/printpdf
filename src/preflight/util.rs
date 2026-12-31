//! Reading lopdf objects without panics: references that may be dangling, numbers that may be
//! integers or reals, rectangles, text strings.

use lopdf::{Document, Object, Stream};

use super::Run;

pub(crate) use crate::object::{look, resolve_checked as resolve, Look};

/// A rectangle `[x0 y0 x1 y1]` as `[left, bottom, right, top]`, normalised.
pub(crate) fn rect(doc: &Document, o: &Object) -> Option<[f64; 4]> {
    let Look::Found(_, Object::Array(items)) = resolve(doc, o) else {
        return None;
    };
    if items.len() != 4 {
        return None;
    }
    let mut v = [0.0f64; 4];
    for (slot, item) in v.iter_mut().zip(items) {
        *slot = resolve(doc, item).number()?;
    }
    let [x0, y0, x1, y1] = v;
    Some([x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)])
}

/// The bytes of a name as text, for messages.
pub(crate) fn name_text(n: &[u8]) -> String {
    String::from_utf8_lossy(n).into_owned()
}

pub(crate) use crate::text_string::decode as text_string;

/// The filter names of a stream, in order. `None` when `/Filter` is not a name or an array of
/// names.
pub(crate) fn filter_names(doc: &Document, s: &Stream) -> Option<Vec<Vec<u8>>> {
    match look(doc, &s.dict, "Filter") {
        Look::Absent => Some(Vec::new()),
        Look::Found(_, Object::Name(n)) => Some(vec![n.clone()]),
        Look::Found(_, Object::Array(items)) => {
            let mut names = Vec::new();
            for item in items {
                match resolve(doc, item) {
                    Look::Found(_, Object::Name(n)) => names.push(n.clone()),
                    _ => return None,
                }
            }
            Some(names)
        }
        _ => None,
    }
}

impl<'a> Run<'a> {
    /// Follows the references of `o`.
    pub fn resolve<'b>(&self, o: &'b Object) -> Look<'b>
    where
        'a: 'b,
    {
        resolve(self.doc, o)
    }

    /// A rectangle.
    pub fn rect<'b>(&self, o: &'b Object) -> Option<[f64; 4]>
    where
        'a: 'b,
    {
        rect(self.doc, o)
    }
}

/// Which allowance a decoded stream is counted against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Budget {
    /// Content streams, which are parsed.
    Content,
    /// Other streams, decoded only to see whether they decode.
    Validation,
}

/// The result of decoding a stream.
pub(crate) enum Decoded {
    Data(Vec<u8>),
    /// The filters are valid but the data is not, or `/Filter` is malformed.
    Failed(String),
    /// Not decoded: a filter for images, or a bound was reached.
    Skipped,
}

/// The filters that can be decoded without an image decoder.
const DECODABLE: [&[u8]; 5] = [
    b"FlateDecode",
    b"LZWDecode",
    b"ASCII85Decode",
    b"ASCIIHexDecode",
    b"RunLengthDecode",
];

/// Decodes a stream within the bounds of the check.
pub(crate) fn decode(run: &mut Run<'_>, s: &Stream, budget: Budget) -> Decoded {
    let Some(names) = filter_names(run.doc, s) else {
        return Decoded::Failed("/Filter is not a name or an array of names".to_string());
    };
    if names.iter().any(|n| !DECODABLE.contains(&n.as_slice())) {
        return Decoded::Skipped;
    }
    let left = match budget {
        Budget::Content => run.content_left,
        Budget::Validation => run.validation_left,
    };
    let cap = left.min(super::MAX_PREFLIGHT_STREAM_BYTES);
    if names.is_empty() {
        if s.content.len() > cap {
            run.sink
                .limit("the limit of decoded stream bytes was reached");
            return Decoded::Skipped;
        }
        deduct(run, budget, s.content.len());
        return Decoded::Data(s.content.clone());
    }
    match s.decompressed_content_with_limit(cap) {
        Ok(data) => {
            deduct(run, budget, data.len());
            Decoded::Data(data)
        }
        Err(lopdf::Error::Decompress(lopdf::DecompressError::MemoryLimitExceeded { .. })) => {
            run.sink
                .limit("the limit of decoded stream bytes was reached");
            Decoded::Skipped
        }
        Err(e) => Decoded::Failed(e.to_string()),
    }
}

fn deduct(run: &mut Run<'_>, budget: Budget, n: usize) {
    let slot = match budget {
        Budget::Content => &mut run.content_left,
        Budget::Validation => &mut run.validation_left,
    };
    *slot = slot.saturating_sub(n);
}
