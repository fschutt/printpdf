//! Reading lopdf objects: numbers, references, number arrays and dictionaries.
//!
//! The readers of the crate (`deserialize`, `forms`, the shading and pattern readers, the SVG
//! import, the standards checks) take values from a PDF through these functions, so they all
//! treat a malformed value the same way:
//!
//! - A number is an integer or a real. A real beyond the range of `f32` (and an infinity) is
//!   clamped to `f32::MIN` or `f32::MAX`, so arrays keep their length and a huge value keeps
//!   its sign. NaN is no number.
//! - References are followed through chains, with lopdf's cycle check. A dangling reference
//!   stays the reference.
//!
//! Readers that expect a dictionary, array, stream, name or integer go through [`dict`],
//! [`array`], [`stream`], [`name`] and [`integer`], so a value written directly and the same
//! value written as an indirect reference (or a chain of references) are read alike.

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

/// `object` as an `f32` if it is an integer or a real other than NaN. Reals beyond the range of
/// `f32` are clamped to it.
pub(crate) fn number(object: &Object) -> Option<f32> {
    match object {
        Object::Integer(i) => Some(*i as f32),
        Object::Real(r) if r.is_nan() => None,
        Object::Real(r) => Some(r.clamp(f64::from(f32::MIN), f64::from(f32::MAX)) as f32),
        _ => None,
    }
}

/// The entries of `array` that are numbers (see [`number`]), in order. Other entries are skipped.
#[cfg(test)]
pub(crate) fn numbers(array: &[Object]) -> Vec<f32> {
    array.iter().filter_map(number).collect()
}

/// Like [`numbers`], with references in each entry followed.
pub(crate) fn numbers_resolved(doc: &Document, array: &[Object]) -> Vec<f32> {
    array
        .iter()
        .filter_map(|object| number(resolve(doc, object)))
        .collect()
}

/// `object` with its references followed, or `object` itself when a reference is dangling.
pub(crate) fn resolve<'a>(doc: &'a Document, object: &'a Object) -> &'a Object {
    doc.dereference(object).map_or(object, |(_, target)| target)
}

/// The result of looking up a key or following a reference.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Look<'a> {
    /// No such key, or the value is `null`.
    Absent,
    /// A reference to an object that does not exist, or a chain of references that is too long.
    Dangling(ObjectId),
    /// The object, and the id of the indirect object it was found in.
    Found(Option<ObjectId>, &'a Object),
}

impl<'a> Look<'a> {
    /// The resolved object, if it was found.
    pub(crate) fn object(self) -> Option<&'a Object> {
        match self {
            Look::Found(_, o) => Some(o),
            _ => None,
        }
    }

    /// The id of the indirect object, or of the dangling reference.
    pub(crate) fn id(self) -> Option<ObjectId> {
        match self {
            Look::Found(id, _) => id,
            Look::Dangling(id) => Some(id),
            Look::Absent => None,
        }
    }

    pub(crate) fn is_absent(self) -> bool {
        matches!(self, Look::Absent)
    }

    /// The dictionary of a dictionary or a stream.
    pub(crate) fn dict(self) -> Option<&'a Dictionary> {
        self.object().and_then(dict_of)
    }

    /// An integer or real as a finite `f64`.
    pub(crate) fn number(self) -> Option<f64> {
        match self.object()? {
            Object::Integer(i) => Some(*i as f64),
            Object::Real(r) if r.is_finite() => Some(*r),
            _ => None,
        }
    }

    pub(crate) fn name(self) -> Option<&'a [u8]> {
        match self.object() {
            Some(Object::Name(n)) => Some(n),
            _ => None,
        }
    }

    pub(crate) fn array(self) -> Option<&'a Vec<Object>> {
        match self.object() {
            Some(Object::Array(a)) => Some(a),
            _ => None,
        }
    }

    pub(crate) fn integer(self) -> Option<i64> {
        match self.object() {
            Some(Object::Integer(i)) => Some(*i),
            _ => None,
        }
    }

    pub(crate) fn boolean(self) -> Option<bool> {
        match self.object() {
            Some(Object::Boolean(b)) => Some(*b),
            _ => None,
        }
    }

    pub(crate) fn string(self) -> Option<&'a [u8]> {
        match self.object() {
            Some(Object::String(s, _)) => Some(s),
            _ => None,
        }
    }
}

/// Follows the references of `object`, reporting absent values and dangling references.
pub(crate) fn resolve_checked<'a>(doc: &'a Document, object: &'a Object) -> Look<'a> {
    let mut current = object;
    let mut id = None;
    for _ in 0..crate::limits::MAX_REFERENCE_HOPS {
        match current {
            Object::Reference(reference) => match doc.objects.get(reference) {
                Some(next) => {
                    id = Some(*reference);
                    current = next;
                }
                None => return Look::Dangling(*reference),
            },
            Object::Null => return Look::Absent,
            other => return Look::Found(id, other),
        }
    }
    match id {
        Some(id) => Look::Dangling(id),
        None => Look::Absent,
    }
}

/// The value of `key` in `dict`, with references followed.
pub(crate) fn look<'a>(doc: &'a Document, dict: &'a Dictionary, key: &str) -> Look<'a> {
    match dict.get(key.as_bytes()) {
        Ok(object) => resolve_checked(doc, object),
        Err(_) => Look::Absent,
    }
}

/// The `N` numbers of the array that `object` is or refers to. `None` if it is no array, or if
/// it does not hold exactly `N` numbers.
pub(crate) fn number_array<const N: usize>(doc: &Document, object: &Object) -> Option<[f32; N]> {
    let array = resolve(doc, object).as_array().ok()?;
    if array.len() != N {
        return None;
    }
    <[f32; N]>::try_from(numbers_resolved(doc, array)).ok()
}

/// The rectangle that `object` is or refers to, as `[llx, lly, urx, ury]` with the corners
/// ordered: a PDF may give any two opposite corners.
pub(crate) fn rect(doc: &Document, object: &Object) -> Option<[f32; 4]> {
    let [x0, y0, x1, y1] = number_array::<4>(doc, object)?;
    Some([x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)])
}

/// The dictionary of an object that is a dictionary or a stream.
pub(crate) fn dict_of(object: &Object) -> Option<&Dictionary> {
    match object {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

/// The dictionary that `object` is or refers to, including the dictionary of a stream.
pub(crate) fn dict<'a>(doc: &'a Document, object: &'a Object) -> Option<&'a Dictionary> {
    dict_of(resolve(doc, object))
}

/// The array that `object` is or refers to.
pub(crate) fn array<'a>(doc: &'a Document, object: &'a Object) -> Option<&'a [Object]> {
    resolve(doc, object).as_array().map(Vec::as_slice).ok()
}

/// The stream that `object` is or refers to.
pub(crate) fn stream<'a>(doc: &'a Document, object: &'a Object) -> Option<&'a Stream> {
    resolve(doc, object).as_stream().ok()
}

/// The name that `object` is or refers to, without the leading slash.
pub(crate) fn name<'a>(doc: &'a Document, object: &'a Object) -> Option<&'a [u8]> {
    match resolve(doc, object) {
        Object::Name(name) => Some(name),
        _ => None,
    }
}

/// The integer that `object` is or refers to.
pub(crate) fn integer(doc: &Document, object: &Object) -> Option<i64> {
    resolve(doc, object).as_i64().ok()
}

#[cfg(test)]
mod tests {
    use lopdf::{dictionary, Object, Stream};

    use super::*;

    #[test]
    fn numbers_are_finite_and_keep_their_place() {
        assert_eq!(number(&Object::Integer(3)), Some(3.0));
        assert_eq!(number(&Object::Real(0.5)), Some(0.5));
        assert_eq!(number(&Object::Real(f64::NAN)), None);
        assert_eq!(number(&Object::Real(f64::INFINITY)), Some(f32::MAX));
        assert_eq!(number(&Object::Real(-1e300)), Some(f32::MIN));
        assert_eq!(number(&Object::Name(b"1".to_vec())), None);
        assert_eq!(
            numbers(&[Object::Integer(1), Object::Null, Object::Real(2.0)]),
            vec![1.0, 2.0]
        );
        // A CMYK colour with a huge component stays four numbers.
        let cmyk = [0.0, 0.0, 0.0, 1e300].map(Object::Real);
        assert_eq!(numbers(&cmyk), vec![0.0, 0.0, 0.0, f32::MAX]);
    }

    #[test]
    fn references_are_followed() {
        let mut doc = Document::new();
        let array = doc.add_object(Object::Array(vec![Object::Integer(1), Object::Integer(2)]));
        let to_array = doc.add_object(Object::Reference(array));
        let missing = Object::Reference((999, 0));

        assert_eq!(
            number_array::<2>(&doc, &Object::Reference(to_array)),
            Some([1.0, 2.0])
        );
        assert_eq!(number_array::<3>(&doc, &Object::Reference(array)), None);
        assert_eq!(resolve(&doc, &missing), &missing);

        let with_nan = Object::Array(vec![Object::Integer(1), Object::Real(f64::NAN)]);
        assert_eq!(number_array::<2>(&doc, &with_nan), None);

        let corners = Object::Array([10, 20, 0, 5].map(Object::Integer).to_vec());
        assert_eq!(rect(&doc, &corners), Some([0.0, 5.0, 10.0, 20.0]));
    }

    #[test]
    fn dictionaries_of_streams() {
        let stream = Object::Stream(Stream::new(dictionary! { "A" => 1 }, Vec::new()));
        assert!(dict_of(&stream).is_some_and(|d| d.has(b"A")));
        assert!(dict_of(&Object::Integer(1)).is_none());
    }

    #[test]
    fn typed_accessors_follow_reference_chains() {
        let mut doc = Document::new();
        let array_id = doc.add_object(Object::Array(vec![Object::Integer(7)]));
        let array_id = doc.add_object(Object::Reference(array_id));
        let dict_id = doc.add_object(dictionary! { "K" => 3 });
        let dict_id = doc.add_object(Object::Reference(dict_id));
        let stream_id = doc.add_object(Stream::new(dictionary! { "S" => 1 }, vec![1, 2]));
        let stream_id = doc.add_object(Object::Reference(stream_id));
        let stream_id = doc.add_object(Object::Reference(stream_id));
        let name_id = doc.add_object(Object::Name(b"DeviceRGB".to_vec()));
        let name_id = doc.add_object(Object::Reference(name_id));
        let int_id = doc.add_object(Object::Integer(42));
        let int_id = doc.add_object(Object::Reference(int_id));

        assert_eq!(
            array(&doc, &Object::Reference(array_id)),
            Some(&[Object::Integer(7)][..])
        );
        assert!(dict(&doc, &Object::Reference(dict_id)).is_some_and(|d| d.has(b"K")));
        // A reference to a stream is a dictionary as well.
        let stream_ref = Object::Reference(stream_id);
        let stream_dict = dict(&doc, &stream_ref).expect("stream dict");
        assert!(stream_dict.has(b"S"));
        assert_eq!(
            stream(&doc, &Object::Reference(stream_id)).map(|s| s.content.as_slice()),
            Some(&[1, 2][..])
        );
        assert_eq!(name(&doc, &Object::Reference(name_id)), Some(&b"DeviceRGB"[..]));
        assert_eq!(integer(&doc, &Object::Reference(int_id)), Some(42));

        let missing = Object::Reference((999, 0));
        assert_eq!(array(&doc, &missing), None);
        assert_eq!(dict(&doc, &missing), None);
        assert_eq!(stream(&doc, &missing), None);
        assert_eq!(name(&doc, &missing), None);
        assert_eq!(integer(&doc, &missing), None);
    }
}
