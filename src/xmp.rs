//! Custom XMP properties in namespaces outside the XMP standard.
//!
//! PDF/A requires an extension schema in the XMP packet for every such namespace (ISO 19005-1,
//! 6.7.8). Saving writes each [`XmpExtension`] in
//! [`XmpMetadata::extensions`](crate::XmpMetadata::extensions) as an extension schema plus the
//! property values.
//!
//! - Written for every conformance. A PDF without PDF/A or PDF/X gets an XMP packet with the
//!   document info and the extensions.
//! - The Factur-X / ZUGFeRD properties of an e-invoice are one such extension
//!   (`FacturXOptions::xmp_extension`, feature `invoice`).
//! - [`XmpExtension::tdm_rep`] declares the text and data mining reservation of the W3C TDMRep
//!   protocol.
//!
//! # Examples
//!
//! ```
//! use printpdf::*;
//!
//! let mut doc = PdfDocument::new("Report");
//! doc.metadata.info.conformance = PdfConformance::A2B_2011_PDF_1_7;
//! doc.metadata.xmp.get_or_insert_with(Default::default).extensions.push(XmpExtension {
//!     schema: "Example Archive Schema".to_string(),
//!     namespace_uri: "urn:example:archive:1#".to_string(),
//!     prefix: "arc".to_string(),
//!     properties: vec![XmpProperty::text("RecordId", "A-2026-17", "The id of the record in the archive")],
//! });
//! let bytes = doc.save(&PdfSaveOptions::default(), &mut Vec::new());
//! let text = String::from_utf8_lossy(&bytes);
//! assert!(text.contains("<arc:RecordId>A-2026-17</arc:RecordId>"));
//! ```

use serde_derive::{Deserialize, Serialize};

use crate::{
    utils::{random_character_string_32, to_pdf_xmp_date},
    xml::{is_ncname, XmlName, XmlWriter},
    PdfMetadata, PdfWarnMsg,
};

/// Custom XMP namespace with its properties, written with a PDF/A extension schema.
///
/// - Add it to [`XmpMetadata::extensions`](crate::XmpMetadata::extensions).
/// - Every property has category `external`; the value type is per property.
/// - Serialized to JSON with camelCase field names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XmpExtension {
    /// Schema name, such as `Factur-X PDFA Extension Schema`.
    pub schema: String,
    /// Namespace URI, such as `urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#`.
    pub namespace_uri: String,
    /// Namespace prefix, such as `fx`.
    pub prefix: String,
    /// Properties with their values.
    pub properties: Vec<XmpProperty>,
}

/// Property of an [`XmpExtension`]. Serialized to JSON with camelCase field names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XmpProperty {
    /// Property name without prefix, such as `ConformanceLevel`.
    pub name: String,
    /// Property value, written as it is (XML-escaped).
    pub value: String,
    /// Description of the property, written to the extension schema.
    pub description: String,
    /// XMP value type declared in the extension schema; defaults to `Text`.
    ///
    /// - The value must use the format of the type, such as `2` for `Integer`, `True` for
    ///   `Boolean` or `2026-12-19T10:00:00+00:00` for `Date`.
    /// - Other simple types are `Real`, `URI`, `URL`, `MIMEType`, `Locale` and `AgentName`.
    #[serde(default = "default_value_type")]
    pub value_type: String,
}

fn default_value_type() -> String {
    "Text".to_string()
}

impl XmpProperty {
    /// Creates a property of value type `Text`.
    pub fn text(name: &str, value: &str, description: &str) -> Self {
        Self {
            name: name.to_string(),
            value: value.to_string(),
            description: description.to_string(),
            value_type: default_value_type(),
        }
    }
}

/// XMP namespace of the TDMRep properties (W3C TDM Reservation Protocol).
pub const TDMREP_XMP_NAMESPACE: &str = "http://www.w3.org/ns/tdmrep/";

/// Namespace of the PDF/A identification (`pdfaid`), ISO 19005.
pub const PDFA_XMP_NAMESPACE: &str = "http://www.aiim.org/pdfa/ns/id/";

/// Namespace of the PDF/UA identification (`pdfuaid`), ISO 14289-1.
pub const PDFUA_XMP_NAMESPACE: &str = "http://www.aiim.org/pdfua/ns/id/";

/// Namespace of the Dublin Core metadata properties (`dc`).
pub const DC_XMP_NAMESPACE: &str = "http://purl.org/dc/elements/1.1/";

impl XmpExtension {
    /// Creates the `tdm` properties of the W3C TDM Reservation Protocol (TDMRep).
    ///
    /// - `tdm:reservation` is `1` when `reserved` (text and data mining rights are reserved,
    ///   EU directive 2019/790 article 4), `0` otherwise.
    /// - `tdm:policy` is the URL of a TDM policy (JSON-LD) with the licensing terms, if any.
    /// - The extension schema declares both, so PDF/A validators accept them.
    ///
    /// See <https://www.w3.org/community/reports/tdmrep/CG-FINAL-tdmrep-20240510/>.
    pub fn tdm_rep(reserved: bool, policy: Option<&str>) -> Self {
        let mut properties = vec![XmpProperty {
            value_type: "Integer".to_string(),
            ..XmpProperty::text(
                "reservation",
                if reserved { "1" } else { "0" },
                "1 if text and data mining rights are reserved, 0 if not",
            )
        }];
        if let Some(policy) = policy {
            properties.push(XmpProperty {
                value_type: "URI".to_string(),
                ..XmpProperty::text("policy", policy, "URL of the TDM policy with the licensing terms")
            });
        }
        Self {
            schema: "TDM Reservation Protocol".to_string(),
            namespace_uri: TDMREP_XMP_NAMESPACE.to_string(),
            prefix: "tdm".to_string(),
            properties,
        }
    }

    /// The PDF/UA identification: `pdfuaid:part` with the part of ISO 14289. Saving adds it
    /// when [`StructureTree::pdf_ua`](crate::StructureTree::pdf_ua) is set.
    pub fn pdf_ua(part: u32) -> Self {
        Self {
            schema: "PDF/UA Universal Accessibility Schema".to_string(),
            namespace_uri: PDFUA_XMP_NAMESPACE.to_string(),
            prefix: "pdfuaid".to_string(),
            properties: vec![XmpProperty {
                value_type: "Integer".to_string(),
                ..XmpProperty::text(
                    "part",
                    &part.to_string(),
                    "Indicates, which part of ISO 14289 standard is followed",
                )
            }],
        }
    }
}

const RDF_NS: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

// Names of the XMP packet. Constants of this crate, so taken as they are.
const N_ABOUT: XmlName<'static> = XmlName::known("rdf:about");
const N_DESCRIPTION: XmlName<'static> = XmlName::known("rdf:Description");
const N_LI: XmlName<'static> = XmlName::known("rdf:li");
const N_PARSE_TYPE: XmlName<'static> = XmlName::known("rdf:parseType");
const N_LANG: XmlName<'static> = XmlName::known("xml:lang");

/// The XMP packet of `metadata`: the document info, the identification of the conformance and
/// the extensions.
///
/// - PDF/A: `pdfaid` and the values of the Info dictionary (no PDF/X fields and no
///   `pdf:Trapped`, which veraPDF does not accept in a PDF/A packet).
/// - PDF/X: the Info values plus `GTS_PDFXVersion` and `pdf:Trapped`.
/// - Any other conformance (written when it has extensions): the PDF/A layout without
///   `pdfaid`.
/// - An extension with a prefix or property name that is not an XML name is left out with a
///   warning.
pub(crate) fn packet(
    metadata: &PdfMetadata,
    claimed_pdfa_level: Option<char>,
    warnings: &mut Vec<PdfWarnMsg>,
) -> String {
    let info = &metadata.info;
    let conformance = &info.conformance;
    let xmp = metadata.xmp.as_ref();
    let rendition = xmp.and_then(|x| x.rendition_class.clone()).unwrap_or_default();
    let pdfx = conformance.pdfa_part().is_none() && conformance.must_have_xmp_metadata();

    let mut w = XmlWriter::new();
    w.processing_instruction(XmlName::known("xpacket"), "begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"");
    w.newline(0);
    w.start(
        XmlName::known("x:xmpmeta"),
        &[(XmlName::known("xmlns:x"), "adobe:ns:meta/"), (XmlName::known("x:xmptk"), "printpdf")],
    );
    w.newline(3);
    w.start(XmlName::known("rdf:RDF"), &[(XmlName::known("xmlns:rdf"), RDF_NS)]);

    if let Some(part) = conformance.pdfa_part() {
        w.newline(6);
        w.start(
            N_DESCRIPTION,
            &[
                (N_ABOUT, ""),
                (XmlName::known("xmlns:pdfaid"), PDFA_XMP_NAMESPACE),
            ],
        );
        w.newline(9);
        w.text_element(XmlName::known("pdfaid:part"), &[], &part.to_string());
        w.newline(9);
        let level = claimed_pdfa_level.unwrap_or('B').to_string();
        w.text_element(XmlName::known("pdfaid:conformance"), &[], &level);
        w.newline(6);
        w.end();
    }

    let mut namespaces = vec![
        (XmlName::known("xmlns:xmp"), "http://ns.adobe.com/xap/1.0/"),
        (XmlName::known("xmlns:dc"), DC_XMP_NAMESPACE),
        (XmlName::known("xmlns:xmpMM"), "http://ns.adobe.com/xap/1.0/mm/"),
        (XmlName::known("xmlns:pdf"), "http://ns.adobe.com/pdf/1.3/"),
    ];
    if pdfx {
        namespaces.push((XmlName::known("xmlns:pdfxid"), "http://www.npes.org/pdfx/ns/id/"));
        namespaces.push((XmlName::known("xmlns:pdfx"), "http://ns.adobe.com/pdfx/1.3/"));
    }
    let mut about = vec![(N_ABOUT, "")];
    about.extend(namespaces);
    w.newline(6);
    w.start(N_DESCRIPTION, &about);

    let property = |w: &mut XmlWriter, name: &'static str, value: &str| {
        w.newline(9);
        w.text_element(XmlName::known(name), &[], value);
    };
    // An RDF container (`rdf:Alt`, `rdf:Seq`, `rdf:Bag`) with one item.
    let container = |w: &mut XmlWriter, name: &'static str, kind: &'static str, lang: bool, value: &str| {
        w.newline(9);
        w.start(XmlName::known(name), &[]);
        w.newline(12);
        w.start(XmlName::known(kind), &[]);
        w.newline(15);
        if lang {
            w.text_element(N_LI, &[(N_LANG, "x-default")], value);
        } else {
            w.text_element(N_LI, &[], value);
        }
        w.newline(12);
        w.end();
        w.newline(9);
        w.end();
    };

    property(&mut w, "xmp:CreateDate", &to_pdf_xmp_date(&info.creation_date));
    property(&mut w, "xmp:ModifyDate", &to_pdf_xmp_date(&info.modification_date));
    property(&mut w, "xmp:MetadataDate", &to_pdf_xmp_date(&info.metadata_date));
    if pdfx {
        property(&mut w, "xmp:Identifier", &info.identifier);
    } else {
        property(&mut w, "xmp:CreatorTool", &info.creator);
    }
    property(&mut w, "dc:format", "application/pdf");
    container(&mut w, "dc:title", "rdf:Alt", true, &info.document_title);
    if pdfx {
        container(&mut w, "dc:creator", "rdf:Seq", true, &info.creator);
        container(&mut w, "dc:subject", "rdf:Bag", true, &info.subject);
        property(&mut w, "dc:identifier", &info.identifier);
        container(&mut w, "dc:publisher", "rdf:Bag", true, &info.producer);
    } else {
        container(&mut w, "dc:creator", "rdf:Seq", false, &info.author);
        container(&mut w, "dc:description", "rdf:Alt", true, &info.subject);
    }
    property(&mut w, "pdf:Producer", &info.producer);
    property(&mut w, "pdf:Keywords", &info.keywords.join(","));
    property(&mut w, "xmpMM:DocumentID", &format!("uuid:{}", random_character_string_32()));
    property(&mut w, "xmpMM:InstanceID", &format!("uuid:{}", random_character_string_32()));
    if pdfx || !rendition.is_empty() {
        property(&mut w, "xmpMM:RenditionClass", &rendition);
    }
    property(&mut w, "xmpMM:VersionID", &info.version.to_string());
    if pdfx {
        let version = conformance.get_identifier_string();
        property(&mut w, "pdfxid:GTS_PDFXVersion", &version);
        property(&mut w, "pdfx:GTS_PDFXVersion", &version);
        property(&mut w, "pdf:Trapped", if info.trapped { "True" } else { "False" });
    }
    w.newline(6);
    w.end();

    for extension in xmp.map(|x| x.extensions.as_slice()).unwrap_or_default() {
        if let Err(e) = write_extension(&mut w, extension) {
            warnings.push(PdfWarnMsg::warning(0, 0, format!("XMP extension {:?} is left out: {e}", extension.schema)));
        }
    }

    w.newline(3);
    w.end(); // rdf:RDF
    w.newline(0);
    w.end(); // x:xmpmeta
    let mut out = w.finish();
    // Padding, so that a tool can update the packet in place.
    for _ in 0..20 {
        out.push('\n');
        out.push_str(&" ".repeat(99));
    }
    out.push_str("\n<?xpacket end=\"w\"?>");
    out
}

/// Writes the extension schema and the values of `extension` as two `rdf:Description`
/// elements. Fails, writing nothing, when a name is not an XML name.
fn write_extension(w: &mut XmlWriter, extension: &XmpExtension) -> Result<(), String> {
    let prefix = &extension.prefix;
    if !is_ncname(prefix) {
        return Err(format!("the prefix {prefix:?} is not an XML name"));
    }
    if matches!(prefix.as_str(), "xml" | "xmlns" | "rdf" | "x" | "pdfaExtension" | "pdfaSchema" | "pdfaProperty") {
        return Err(format!("the prefix {prefix:?} is reserved"));
    }
    let mut names = Vec::with_capacity(extension.properties.len());
    for p in &extension.properties {
        let name = format!("{prefix}:{}", p.name);
        if XmlName::parse(&name).is_none() {
            return Err(format!("the property name {:?} is not an XML name", p.name));
        }
        if !is_ncname(&p.value_type) {
            return Err(format!("the value type {:?} is not an XML name", p.value_type));
        }
        names.push(name);
    }
    let xmlns = format!("xmlns:{prefix}");

    let text = |w: &mut XmlWriter, indent: usize, name: &'static str, value: &str| {
        w.newline(indent);
        w.text_element(XmlName::known(name), &[], value);
    };
    let resource = [(N_PARSE_TYPE, "Resource")];

    w.newline(6);
    w.start(
        N_DESCRIPTION,
        &[
            (N_ABOUT, ""),
            (XmlName::known("xmlns:pdfaExtension"), "http://www.aiim.org/pdfa/ns/extension/"),
            (XmlName::known("xmlns:pdfaSchema"), "http://www.aiim.org/pdfa/ns/schema#"),
            (XmlName::known("xmlns:pdfaProperty"), "http://www.aiim.org/pdfa/ns/property#"),
        ],
    );
    w.newline(9);
    w.start(XmlName::known("pdfaExtension:schemas"), &[]);
    w.newline(12);
    w.start(XmlName::known("rdf:Bag"), &[]);
    w.newline(15);
    w.start(N_LI, &resource);
    text(w, 18, "pdfaSchema:schema", &extension.schema);
    text(w, 18, "pdfaSchema:namespaceURI", &extension.namespace_uri);
    text(w, 18, "pdfaSchema:prefix", prefix);
    w.newline(18);
    w.start(XmlName::known("pdfaSchema:property"), &[]);
    w.newline(21);
    w.start(XmlName::known("rdf:Seq"), &[]);
    for p in &extension.properties {
        w.newline(24);
        w.start(N_LI, &resource);
        text(w, 27, "pdfaProperty:name", &p.name);
        text(w, 27, "pdfaProperty:valueType", &p.value_type);
        text(w, 27, "pdfaProperty:category", "external");
        text(w, 27, "pdfaProperty:description", &p.description);
        w.newline(24);
        w.end();
    }
    for indent in [21, 18, 15, 12, 9, 6] {
        w.newline(indent);
        w.end();
    }

    w.newline(6);
    // Checked above: the prefix and the property names are NCNames.
    w.start(N_DESCRIPTION, &[(N_ABOUT, ""), (XmlName::known(&xmlns), &extension.namespace_uri)]);
    for (p, name) in extension.properties.iter().zip(&names) {
        w.newline(9);
        w.text_element(XmlName::known(name), &[], &p.value);
    }
    w.newline(6);
    w.end();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PdfConformance, XmpMetadata};

    fn with(extensions: Vec<XmpExtension>) -> (String, Vec<PdfWarnMsg>) {
        let mut metadata = PdfMetadata::default();
        metadata.info.conformance = PdfConformance::A2B_2011_PDF_1_7;
        metadata.info.document_title = "a </dc:title> b".to_string();
        metadata.xmp = Some(XmpMetadata { extensions, ..Default::default() });
        let mut warnings = Vec::new();
        (packet(&metadata, Some('B'), &mut warnings), warnings)
    }

    #[test]
    fn extensions_go_inside_rdf_and_are_escaped() {
        let ext = XmpExtension {
            schema: "S".into(),
            namespace_uri: "urn:x#\"".into(),
            prefix: "x1".into(),
            properties: vec![
                XmpProperty::text("P", "a<b", "d"),
                XmpProperty { value_type: "Integer".into(), ..XmpProperty::text("N", "2", "n") },
            ],
        };
        let (xmp, warnings) = with(vec![ext]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(xmp.contains("<x1:P>a&lt;b</x1:P>"), "{xmp}");
        assert!(xmp.contains("xmlns:x1=\"urn:x#&quot;\""), "{xmp}");
        assert!(xmp.contains("<pdfaSchema:prefix>x1</pdfaSchema:prefix>"));
        assert!(xmp.contains("<pdfaProperty:valueType>Integer</pdfaProperty:valueType>"));
        assert!(xmp.contains("<pdfaProperty:valueType>Text</pdfaProperty:valueType>"));
        assert!(xmp.contains("<rdf:li xml:lang=\"x-default\">a &lt;/dc:title&gt; b</rdf:li>"));
        assert!(xmp.find("<x1:P>").unwrap() < xmp.find("</rdf:RDF>").unwrap());
        assert!(xmp.trim_end().ends_with("<?xpacket end=\"w\"?>"));
    }

    #[test]
    fn names_that_are_not_xml_names_are_left_out() {
        let bad_prefix = XmpExtension {
            schema: "S".into(),
            namespace_uri: "urn:x#".into(),
            prefix: "x><evil".into(),
            properties: vec![XmpProperty::text("P", "v", "d")],
        };
        let bad_property = XmpExtension {
            prefix: "ok".into(),
            properties: vec![XmpProperty::text("P Q", "v", "d")],
            ..bad_prefix.clone()
        };
        let (xmp, warnings) = with(vec![bad_prefix, bad_property]);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(!xmp.contains("evil") && !xmp.contains("P Q"), "{xmp}");
    }

    #[test]
    fn tdm_rep_declares_its_value_types() {
        let (xmp, _) = with(vec![XmpExtension::tdm_rep(true, Some("https://example.com/tdm/policy.json"))]);
        assert!(xmp.contains("<tdm:reservation>1</tdm:reservation>"), "{xmp}");
        assert!(xmp.contains("<tdm:policy>https://example.com/tdm/policy.json</tdm:policy>"));
        assert!(xmp.contains("<pdfaProperty:valueType>URI</pdfaProperty:valueType>"));
        assert_eq!(XmpExtension::tdm_rep(false, None).properties.len(), 1);
    }
}
