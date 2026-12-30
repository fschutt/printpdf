//! XMP metadata: a reader that checks that the packet is well-formed XML, and the PDF/A
//! identification read through it.
//!
//! - [`Reader`] gives the packet as [`Event`]s: tags with their attributes, and text with its
//!   references resolved. It stops at the first well-formedness error.
//! - It reads no DTD: the only entities are `&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;` and
//!   character references, so a packet cannot pull in files or expand entities.
//! - [`pdfa_id`] looks up `part` and `conformance` by the namespace URI, whatever prefix the
//!   packet binds to it.

use xmlparser::{ElementEnd, Token, Tokenizer};

use crate::xml::is_xml_char;
use crate::xmp::{DC_XMP_NAMESPACE, PDFA_XMP_NAMESPACE, PDFUA_XMP_NAMESPACE};

/// The deepest element nesting that is accepted.
use super::MAX_NESTING_DEPTH as MAX_DEPTH;

/// One piece of an XML document, as [`Reader::next`] gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Event<'a> {
    /// An opening tag. An empty-element tag (`<a/>`) gives a `Start` and an `End`.
    Start {
        name: &'a str,
        /// Names and values, with references resolved and white space normalized.
        attributes: Vec<(&'a str, String)>,
    },
    End {
        name: &'a str,
    },
    /// Character data with references resolved, or a CDATA section as it is.
    Text(String),
}

/// Reads an XML document event by event with xmlparser's tokenizer, resolving references and
/// checking nesting, root count and depth. Comments, processing instructions, declarations and
/// DTD tokens are skipped without expanding entities.
pub(crate) struct Reader<'a> {
    text: &'a str,
    tokens: Tokenizer<'a>,
    open: Vec<String>,
    roots: usize,
    /// The end of an empty-element tag, given by the next call.
    pending_end: Option<&'a str>,
    failed: bool,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
        Reader {
            text,
            tokens: Tokenizer::from(text),
            open: Vec::new(),
            roots: 0,
            pending_end: None,
            failed: false,
        }
    }

    /// The next event, `Ok(None)` at the end of a well-formed document. After an error every
    /// call returns `Ok(None)`.
    pub(crate) fn next(&mut self) -> Result<Option<Event<'a>>, String> {
        if self.failed {
            return Ok(None);
        }
        let event = self.read();
        if event.is_err() {
            self.failed = true;
        }
        event
    }

    fn read(&mut self) -> Result<Option<Event<'a>>, String> {
        if let Some(name) = self.pending_end.take() {
            return Ok(Some(Event::End { name }));
        }
        loop {
            let token = match self.tokens.next() {
                None => {
                    if let Some(open) = self.open.last() {
                        return Err(format!("the element <{open}> is not closed"));
                    }
                    if self.roots == 0 {
                        return Err("there is no root element".to_string());
                    }
                    return Ok(None);
                }
                Some(Ok(token)) => token,
                Some(Err(e)) => return Err(e.to_string()),
            };
            match token {
                Token::ElementStart { span, .. } => {
                    // The tokenizer has read `<name`; the qname is the slice after `<`.
                    let name = self
                        .text
                        .get(span.start().saturating_add(1)..span.end())
                        .unwrap_or("");
                    if name.is_empty() {
                        return Err("a tag has no name".to_string());
                    }
                    let mut attributes: Vec<(&'a str, String)> = Vec::new();
                    let empty = loop {
                        match self.tokens.next() {
                            Some(Ok(Token::Attribute { local, value, span, .. })) => {
                                let attr = self
                                    .text
                                    .get(span.start()..local.end())
                                    .unwrap_or("");
                                if attributes.iter().any(|(n, _)| *n == attr) {
                                    return Err(format!("the attribute {attr} is given twice"));
                                }
                                let decoded = unescape(value.as_str(), value.start(), true)?;
                                attributes.push((attr, decoded));
                            }
                            Some(Ok(Token::ElementEnd { end: ElementEnd::Open, .. })) => break false,
                            Some(Ok(Token::ElementEnd { end: ElementEnd::Empty, .. })) => break true,
                            Some(Ok(_)) => {
                                return Err("unexpected token inside a tag".to_string());
                            }
                            Some(Err(e)) => return Err(e.to_string()),
                            None => return Err("unexpected end inside a tag".to_string()),
                        }
                    };
                    if self.open.is_empty() {
                        self.roots = self.roots.saturating_add(1);
                        if self.roots > 1 {
                            return Err("a second root element starts".to_string());
                        }
                    }
                    if empty {
                        self.pending_end = Some(name);
                    } else {
                        if self.open.len() >= MAX_DEPTH {
                            return Err(format!(
                                "the elements are nested more than {MAX_DEPTH} levels deep"
                            ));
                        }
                        self.open.push(name.to_string());
                    }
                    return Ok(Some(Event::Start { name, attributes }));
                }
                Token::ElementEnd { end: ElementEnd::Close(..), span } => {
                    let tag_start = span.start().saturating_add(2);
                    let tag = self
                        .text
                        .get(tag_start..span.end().saturating_sub(1))
                        .unwrap_or("");
                    let name = tag.trim_end_matches(is_xml_space);
                    match self.open.pop() {
                        Some(open) if open == name => {}
                        Some(open) => {
                            return Err(format!(
                                "the closing tag </{name}> does not match <{open}>"
                            ))
                        }
                        None => return Err(format!("the closing tag </{name}> has no opening tag")),
                    }
                    let name = self
                        .text
                        .get(tag_start..tag_start.saturating_add(name.len()))
                        .unwrap_or("");
                    return Ok(Some(Event::End { name }));
                }
                Token::Text { text } => {
                    if self.open.is_empty() {
                        if text.as_str().chars().all(is_xml_space) {
                            continue;
                        }
                        return Err(format!(
                            "text outside of the root element at byte {}",
                            text.start()
                        ));
                    }
                    let decoded = unescape(text.as_str(), text.start(), false)?;
                    return Ok(Some(Event::Text(decoded)));
                }
                Token::Cdata { text, .. } => {
                    if self.open.is_empty() {
                        return Err("a CDATA section is outside of the root element".to_string());
                    }
                    return Ok(Some(Event::Text(text.as_str().to_string())));
                }
                Token::Declaration { .. }
                | Token::ProcessingInstruction { .. }
                | Token::Comment { .. }
                | Token::DtdStart { .. }
                | Token::EmptyDtd { .. }
                | Token::EntityDeclaration { .. }
                | Token::DtdEnd { .. } => continue,
                Token::Attribute { .. } => return Err("an attribute is outside of a tag".to_string()),
                Token::ElementEnd { end: ElementEnd::Open | ElementEnd::Empty, .. } => {
                    return Err("an element end is outside of a tag".to_string());
                }
            }
        }
    }
}

fn is_xml_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\r' | '\n')
}

/// `raw` with its references resolved. In an attribute value, a tab, line feed or carriage
/// return becomes a space (a character reference to one stays).
fn unescape(raw: &str, at: usize, attribute: bool) -> Result<String, String> {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        push_text(&mut out, rest.get(..amp).unwrap_or(""), attribute);
        let after = rest.get(amp.saturating_add(1)..).unwrap_or("");
        let offset = at
            .saturating_add(raw.len().saturating_sub(rest.len()))
            .saturating_add(amp);
        let bad = || format!("a & at byte {offset} does not start a valid reference; write &amp;");
        let semi = after.bytes().take(12).position(|b| b == b';');
        let name = semi.and_then(|s| after.get(..s)).ok_or_else(bad)?;
        let c = match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let number = name.strip_prefix('#').ok_or_else(bad)?;
                let code = match number.strip_prefix('x') {
                    Some(hex) if !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()) => {
                        u32::from_str_radix(hex, 16).ok()
                    }
                    None if !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()) => {
                        number.parse::<u32>().ok()
                    }
                    _ => None,
                };
                code.and_then(char::from_u32)
                    .filter(|&c| is_xml_char(c))
                    .ok_or_else(bad)?
            }
        };
        out.push(c);
        rest = after.get(name.len().saturating_add(1)..).unwrap_or("");
    }
    push_text(&mut out, rest, attribute);
    Ok(out)
}

fn push_text(out: &mut String, text: &str, attribute: bool) {
    if attribute {
        out.extend(text.chars().map(|c| if is_xml_space(c) { ' ' } else { c }));
    } else {
        out.push_str(text);
    }
}

/// Checks that `text` is well-formed XML: tags nest, attributes are quoted and given once,
/// `&` starts a valid reference and there is one root element. It does not read a DTD and does
/// not check that prefixes are declared.
pub(crate) fn check_well_formed(text: &str) -> Result<(), String> {
    let mut reader = Reader::new(text);
    while reader.next()?.is_some() {}
    Ok(())
}

/// The namespace URI that `prefix` is bound to (`None`: the default namespace) in `scopes`,
/// innermost first.
fn namespace<'s>(
    scopes: &'s [Vec<(Option<&str>, String)>],
    prefix: Option<&str>,
) -> Option<&'s str> {
    scopes
        .iter()
        .rev()
        .flat_map(|scope| scope.iter())
        .find(|(p, _)| *p == prefix)
        .map(|(_, uri)| uri.as_str())
}

/// The local name of `qname` if it is in the namespace `ns`. Attributes without a prefix are in
/// no namespace.
fn local_in<'n>(
    scopes: &[Vec<(Option<&str>, String)>],
    qname: &'n str,
    attribute: bool,
    ns: &str,
) -> Option<&'n str> {
    let (prefix, local) = match qname.split_once(':') {
        Some((prefix, local)) => (Some(prefix), local),
        None if attribute => return None,
        None => (None, qname),
    };
    (namespace(scopes, prefix) == Some(ns)).then_some(local)
}

/// `pdfaid:part` and `pdfaid:conformance` of an XMP packet, as elements or as attributes, with
/// any prefix bound to the PDF/A identification namespace. Values found before a
/// well-formedness error are kept; empty values count as missing.
pub(crate) fn pdfa_id(text: &str) -> (Option<String>, Option<String>) {
    let [part, conformance] = properties(text, PDFA_XMP_NAMESPACE, ["part", "conformance"]);
    (part, conformance)
}

/// `pdfuaid:part` of an XMP packet, read like [`pdfa_id`].
pub(crate) fn pdfua_part(text: &str) -> Option<String> {
    let [part] = properties(text, PDFUA_XMP_NAMESPACE, ["part"]);
    part
}

/// The text of `dc:title` of an XMP packet (the text of all its language alternatives), read
/// like [`pdfa_id`].
pub(crate) fn dc_title(text: &str) -> Option<String> {
    let [title] = properties(text, DC_XMP_NAMESPACE, ["title"]);
    title
}

/// The first non-empty value of each property in `names` of the namespace `ns`: the text of an
/// element (with the text of the elements in it) or the value of an attribute.
fn properties<const N: usize>(text: &str, ns: &str, names: [&str; N]) -> [Option<String>; N] {
    let mut reader = Reader::new(text);
    let mut scopes: Vec<Vec<(Option<&str>, String)>> = Vec::new();
    let mut found: [Option<String>; N] = std::array::from_fn(|_| None);
    // The element being read: its depth, the index of its name, and its text so far.
    let mut reading: Option<(usize, usize, String)> = None;

    fn keep(slot: Option<&mut Option<String>>, value: &str) {
        let value = value.trim();
        if let Some(slot) = slot {
            if slot.is_none() && !value.is_empty() {
                *slot = Some(value.to_string());
            }
        }
    }

    while let Ok(Some(event)) = reader.next() {
        match event {
            Event::Start { name, attributes } => {
                let scope = attributes
                    .iter()
                    .filter_map(|(n, v)| match *n {
                        "xmlns" => Some((None, v.clone())),
                        n => n.strip_prefix("xmlns:").map(|p| (Some(p), v.clone())),
                    })
                    .collect();
                scopes.push(scope);
                for (n, v) in &attributes {
                    let index = local_in(&scopes, n, true, ns)
                        .and_then(|local| names.iter().position(|&w| w == local));
                    if let Some(i) = index {
                        keep(found.get_mut(i), v);
                    }
                }
                // The texts of the elements inside the one being read are kept apart.
                if let Some((_, _, value)) = &mut reading {
                    value.push(' ');
                }
                if reading.is_none() {
                    reading = local_in(&scopes, name, false, ns)
                        .and_then(|local| names.iter().position(|&w| w == local))
                        .map(|i| (scopes.len(), i, String::new()));
                }
            }
            Event::Text(t) => {
                if let Some((_, _, value)) = &mut reading {
                    value.push_str(&t);
                }
            }
            Event::End { .. } => {
                if reading
                    .as_ref()
                    .is_some_and(|(depth, _, _)| *depth == scopes.len())
                {
                    if let Some((_, i, value)) = reading.take() {
                        keep(found.get_mut(i), &value);
                    }
                }
                scopes.pop();
            }
        }
        if found.iter().all(Option::is_some) {
            break;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(text: &str) -> Result<Vec<Event<'_>>, String> {
        let mut reader = Reader::new(text);
        let mut out = Vec::new();
        while let Some(e) = reader.next()? {
            out.push(e);
        }
        Ok(out)
    }

    #[test]
    fn well_formedness() {
        let ok = check_well_formed;
        let sample =
            "<a><b x=\"1\" y='2'><c/><!-- c --><?pi x?><![CDATA[<>&]]>t&amp;&#65;&#x41;</b></a>";
        assert_eq!(ok(sample), Ok(()));
        assert_eq!(ok("\u{FEFF}<?xml version=\"1.0\"?>\n<a/>\n"), Ok(()));
        for bad in [
            "<a>",
            "<a></b>",
            "<a/><b/>",
            "text",
            "<a>&nbsp;</a>",
            "<a>&#0;</a>",
            "<a x=1/>",
            "<a x=\"<\"/>",
            "<a x=\"1\"y=\"2\"/>",
            "<a x=\"1\" x=\"2\"/>",
            "<a> 1 < 2 </a>",
            "<![CDATA[x]]><a/>",
            "",
        ] {
            assert!(ok(bad).is_err(), "{bad:?}");
        }
        assert!(ok(&"<a>".repeat(300)).is_err());
    }

    #[test]
    fn events_resolve_references() {
        let got = events("<a k=\"1&amp;\n2\"><b/>x&lt;&#x41;</a>").unwrap();
        assert_eq!(
            got,
            vec![
                Event::Start {
                    name: "a",
                    attributes: vec![("k", "1& 2".to_string())]
                },
                Event::Start {
                    name: "b",
                    attributes: vec![]
                },
                Event::End { name: "b" },
                Event::Text("x<A".to_string()),
                Event::End { name: "a" },
            ]
        );
    }

    #[test]
    fn pdfa_id_goes_by_namespace() {
        let id = |s: &str| pdfa_id(s);
        let some = |p: &str, c: &str| (Some(p.to_string()), Some(c.to_string()));
        assert_eq!(
            id("<r xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\">\
                <pdfaid:part> 2 </pdfaid:part><pdfaid:conformance>B</pdfaid:conformance></r>"),
            some("2", "B")
        );
        assert_eq!(
            id("<r xmlns:i=\"http://www.aiim.org/pdfa/ns/id/\"><d i:part=\"3\" i:conformance=\"A\"/></r>"),
            some("3", "A")
        );
        assert_eq!(
            id("<r><part xmlns=\"http://www.aiim.org/pdfa/ns/id/\">1</part></r>"),
            (Some("1".to_string()), None)
        );
        // Another namespace, a prefix that is not declared, or a name in a comment, do not count.
        assert_eq!(
            id("<r xmlns:pdfaid=\"urn:other\"><pdfaid:part>2</pdfaid:part></r>"),
            (None, None)
        );
        assert_eq!(id("<r><pdfaid:part>2</pdfaid:part></r>"), (None, None));
        assert_eq!(
            id(
                "<r xmlns:p=\"http://www.aiim.org/pdfa/ns/id/\"><!-- <p:part>1</p:part> -->\
                <p:part>2</p:part></r>"
            ),
            (Some("2".to_string()), None)
        );
        // A declaration goes out of scope with its element.
        assert_eq!(
            id("<r><a xmlns:p=\"http://www.aiim.org/pdfa/ns/id/\"/><p:part>2</p:part></r>"),
            (None, None)
        );
    }
}
