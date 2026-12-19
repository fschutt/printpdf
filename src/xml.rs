//! XML output: a writer that escapes every value and checks every name.
//!
//! The XMP metadata, the SVG of [`render`](crate::render) and the form field SVG are written
//! through [`XmlWriter`], so a string from a PDF, an HTML file or the caller cannot end the text,
//! attribute or element it is written into.
//!
//! - Element and attribute names are [`XmlName`]s: checked once when they come from data, and
//!   taken as they are when they are constants in this crate.
//! - Text and attribute values are escaped when they are written. Characters that XML 1.0 does
//!   not allow (most control characters, U+FFFE, U+FFFF) become U+FFFD.
//! - Numbers are written by [`num`], which writes 0 for NaN and the infinities.
//! - Elements close in the order they were opened. [`XmlWriter::finish`] closes the ones that
//!   are still open.
//! - Numbers are written by [`num`], which writes 0 for NaN and the infinities.

/// Name of an XML element or attribute, such as `svg` or `rdf:about`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct XmlName<'a>(&'a str);

impl<'a> XmlName<'a> {
    /// A name that is a constant of this crate. Not checked in release builds: names that come
    /// from data go through [`XmlName::parse`].
    pub(crate) const fn known(name: &'a str) -> Self {
        XmlName(name)
    }

    /// `name` if it is a valid XML name with at most one `:` (a qualified name, such as
    /// `fx:Version`), `None` otherwise.
    pub(crate) fn parse(name: &'a str) -> Option<Self> {
        let mut parts = name.split(':');
        let first = parts.next()?;
        let second = parts.next();
        if parts.next().is_some() || !is_ncname(first) || second.is_some_and(|s| !is_ncname(s)) {
            return None;
        }
        Some(XmlName(name))
    }

    pub(crate) fn as_str(&self) -> &'a str {
        self.0
    }
}

/// Whether `name` is an XML name without a colon (an NCName of the namespaces specification).
pub(crate) fn is_ncname(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(is_name_start) && chars.all(is_name_char)
}

fn is_name_start(c: char) -> bool {
    matches!(c,
        'A'..='Z' | '_' | 'a'..='z'
        | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}' | '\u{F8}'..='\u{2FF}'
        | '\u{370}'..='\u{37D}' | '\u{37F}'..='\u{1FFF}' | '\u{200C}'..='\u{200D}'
        | '\u{2070}'..='\u{218F}' | '\u{2C00}'..='\u{2FEF}' | '\u{3001}'..='\u{D7FF}'
        | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}' | '\u{10000}'..='\u{EFFFF}')
}

fn is_name_char(c: char) -> bool {
    is_name_start(c)
        || matches!(c, '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}')
}

/// `value` as text of an attribute or element: `0` when it is NaN or infinite.
pub(crate) fn num(value: f32) -> String {
    if value.is_finite() {
        value.to_string()
    } else {
        "0".to_string()
    }
}

/// Attributes built up one by one, with values of their own.
#[derive(Debug, Default, Clone)]
pub(crate) struct Attrs(Vec<(XmlName<'static>, String)>);

impl Attrs {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Adds `name` (a constant of this crate) with `value`.
    pub(crate) fn with(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.0.push((XmlName::known(name), value.into()));
        self
    }

    /// Adds `name` with the number `value` (see [`num`]).
    pub(crate) fn num(self, name: &'static str, value: f32) -> Self {
        self.with(name, num(value))
    }

    /// The attributes as [`XmlWriter`] takes them.
    pub(crate) fn pairs(&self) -> Vec<(XmlName<'static>, &str)> {
        self.0.iter().map(|(name, value)| (*name, value.as_str())).collect()
    }
}

/// `matrix(a b c d e f)` for an SVG `transform`, with [`num`] for each value.
pub(crate) fn matrix(m: [f32; 6]) -> String {
    let [a, b, c, d, e, f] = m.map(num);
    format!("matrix({a} {b} {c} {d} {e} {f})")
}

/// Writes an XML document into a string, element by element.
#[derive(Debug, Default)]
pub(crate) struct XmlWriter {
    out: String,
    open: Vec<String>,
}

impl XmlWriter {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Bytes written so far.
    pub(crate) fn len(&self) -> usize {
        self.out.len()
    }

    /// Opens element `name` with `attributes`.
    pub(crate) fn start(&mut self, name: XmlName<'_>, attributes: &[(XmlName<'_>, &str)]) {
        self.open_tag(name, attributes);
        self.out.push('>');
        self.open.push(name.as_str().to_string());
    }

    /// Writes element `name` with `attributes` and no content.
    pub(crate) fn empty(&mut self, name: XmlName<'_>, attributes: &[(XmlName<'_>, &str)]) {
        self.open_tag(name, attributes);
        self.out.push_str("/>");
    }

    /// Writes element `name` with `attributes` and `text` as its content.
    pub(crate) fn text_element(&mut self, name: XmlName<'_>, attributes: &[(XmlName<'_>, &str)], text: &str) {
        self.start(name, attributes);
        self.text(text);
        self.end();
    }

    /// Closes the element opened last. Does nothing when none is open.
    pub(crate) fn end(&mut self) {
        if let Some(name) = self.open.pop() {
            self.out.push_str("</");
            self.out.push_str(&name);
            self.out.push('>');
        }
    }

    /// Writes `text` as character data.
    pub(crate) fn text(&mut self, text: &str) {
        escape_into(&mut self.out, text, false);
    }

    /// Writes a line break and `indent` spaces, for output that people read (XMP).
    pub(crate) fn newline(&mut self, indent: usize) {
        self.out.push('\n');
        self.out.extend(std::iter::repeat(' ').take(indent));
    }

    /// Writes `text` as a comment. Characters other than ASCII letters, digits, spaces and
    /// `*'".,:;/_+=()` become `_`, so the comment cannot hold `--` or end early.
    pub(crate) fn comment(&mut self, text: &str) {
        self.out.push_str("<!-- ");
        self.out.extend(text.chars().map(|c| {
            if c.is_ascii_alphanumeric() || " *'\".,:;/_+=()".contains(c) {
                c
            } else {
                '_'
            }
        }));
        self.out.push_str(" -->");
    }

    /// Writes the processing instruction `<?target data?>`. `data` is a constant of this crate
    /// (the `xpacket` header); `?>` in it is left out.
    pub(crate) fn processing_instruction(&mut self, target: XmlName<'_>, data: &str) {
        self.out.push_str("<?");
        self.out.push_str(target.as_str());
        self.out.push(' ');
        self.out.push_str(&data.replace("?>", ""));
        self.out.push_str("?>");
    }

    /// Appends `fragment`, with the elements it left open closed.
    pub(crate) fn append(&mut self, fragment: XmlWriter) {
        self.out.push_str(&fragment.finish());
    }

    /// Closes the open elements and returns the document.
    pub(crate) fn finish(mut self) -> String {
        while !self.open.is_empty() {
            self.end();
        }
        self.out
    }

    fn open_tag(&mut self, name: XmlName<'_>, attributes: &[(XmlName<'_>, &str)]) {
        self.out.push('<');
        self.out.push_str(name.as_str());
        for (key, value) in attributes {
            self.out.push(' ');
            self.out.push_str(key.as_str());
            self.out.push_str("=\"");
            escape_into(&mut self.out, value, true);
            self.out.push('"');
        }
    }
}

/// Whether XML 1.0 allows `c` in a document.
fn is_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)
}

/// Appends `text` escaped as element text (`attribute` false) or as an attribute value.
///
/// A copy of `encode_into` of `azul_core::xml_html` (azul is an optional dependency), with two
/// changes:
///
/// - Characters that XML 1.0 does not allow become U+FFFD instead of being left out, so the
///   output shows that something was there.
/// - In attributes, tab, line feed and carriage return become character references, which keeps
///   them: a parser turns them into spaces otherwise.
fn escape_into(out: &mut String, text: &str, attribute: bool) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\'' if attribute => out.push_str("&apos;"),
            '\t' if attribute => out.push_str("&#9;"),
            '\n' if attribute => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            c if !is_xml_char(c) => out.push('\u{FFFD}'),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SVG: XmlName<'static> = XmlName::known("svg");
    const TEXT: XmlName<'static> = XmlName::known("text");
    const X: XmlName<'static> = XmlName::known("x");

    #[test]
    fn values_cannot_leave_their_place() {
        let mut w = XmlWriter::new();
        w.start(SVG, &[(X, "1\" onload=\"alert(1)")]);
        w.text_element(TEXT, &[], "</text><script>\u{1}");
        w.comment("--> <script>");
        let out = w.finish();
        assert_eq!(
            out,
            "<svg x=\"1&quot; onload=&quot;alert(1)\"><text>&lt;/text&gt;&lt;script&gt;\u{FFFD}</text>\
             <!-- ___ _script_ --></svg>"
        );
    }

    #[test]
    fn names_from_data_are_checked() {
        assert!(XmlName::parse("fx:ConformanceLevel").is_some());
        assert!(XmlName::parse("tdm").is_some());
        for bad in ["", "a b", "x>", "a:b:c", ":a", "1a", "a\"", "a/"] {
            assert!(XmlName::parse(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn text_keeps_quotes_and_numbers_are_finite() {
        let mut w = XmlWriter::new();
        w.text_element(XmlName::known("style"), &[], "a { font-family: \"F\" } ]]> </style>");
        assert_eq!(w.finish(), "<style>a { font-family: \"F\" } ]]&gt; &lt;/style&gt;</style>");
        assert_eq!((num(f32::NAN), num(f32::INFINITY), num(1.5)), ("0".into(), "0".into(), "1.5".into()));
        assert_eq!(matrix([1.0, 0.0, 0.0, 1.0, f32::NAN, 2.5]), "matrix(1 0 0 1 0 2.5)");
        let attrs = Attrs::new().num("x", 1.0).with("fill", "a\"b");
        let mut w = XmlWriter::new();
        w.empty(XmlName::known("rect"), &attrs.pairs());
        assert_eq!(w.finish(), "<rect x=\"1\" fill=\"a&quot;b\"/>");
    }
}
