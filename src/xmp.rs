//! Custom XMP properties in namespaces outside the XMP standard.
//!
//! PDF/A requires an extension schema in the XMP packet for every such namespace (ISO 19005-1,
//! 6.7.8). Saving writes each [`XmpExtension`] in
//! [`XmpMetadata::extensions`](crate::XmpMetadata::extensions) as an extension schema plus the
//! property values.
//!
//! - Written only when the conformance writes XMP metadata (PDF/A and most PDF/X variants).
//! - The Factur-X / ZUGFeRD properties of an e-invoice are one such extension
//!   ([`EInvoiceOptions::xmp_extension`](crate::EInvoiceOptions::xmp_extension)).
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

impl XmpExtension {
    /// Returns two `rdf:Description` elements, the extension schema and the values.
    pub(crate) fn rdf_descriptions(&self) -> String {
        use crate::render::escape_xml_text as esc;
        let prefix = esc(&self.prefix);
        let ns = esc(&self.namespace_uri);
        let mut schema_properties = String::new();
        let mut values = String::new();
        for p in &self.properties {
            let name = esc(&p.name);
            schema_properties.push_str(&format!(
                "
                     <rdf:li rdf:parseType=\"Resource\">
                        <pdfaProperty:name>{name}</pdfaProperty:name>
                        <pdfaProperty:valueType>{}</pdfaProperty:valueType>
                        <pdfaProperty:category>external</pdfaProperty:category>
                        <pdfaProperty:description>{}</pdfaProperty:description>
                     </rdf:li>",
                esc(&p.value_type),
                esc(&p.description)
            ));
            values.push_str(&format!("\n         <{prefix}:{name}>{}</{prefix}:{name}>", esc(&p.value)));
        }
        format!(
            "      <rdf:Description rdf:about=\"\"
            xmlns:pdfaExtension=\"http://www.aiim.org/pdfa/ns/extension/\"
            xmlns:pdfaSchema=\"http://www.aiim.org/pdfa/ns/schema#\"
            xmlns:pdfaProperty=\"http://www.aiim.org/pdfa/ns/property#\">
         <pdfaExtension:schemas>
            <rdf:Bag>
               <rdf:li rdf:parseType=\"Resource\">
                  <pdfaSchema:schema>{schema}</pdfaSchema:schema>
                  <pdfaSchema:namespaceURI>{ns}</pdfaSchema:namespaceURI>
                  <pdfaSchema:prefix>{prefix}</pdfaSchema:prefix>
                  <pdfaSchema:property>
                     <rdf:Seq>{schema_properties}
                     </rdf:Seq>
                  </pdfaSchema:property>
               </rdf:li>
            </rdf:Bag>
         </pdfaExtension:schemas>
      </rdf:Description>
      <rdf:Description rdf:about=\"\" xmlns:{prefix}=\"{ns}\">{values}
      </rdf:Description>
",
            schema = esc(&self.schema),
        )
    }
}

/// Inserts the descriptions of `extensions` into `xmp` before `</rdf:RDF>`.
pub(crate) fn add_extensions(xmp: String, extensions: &[XmpExtension]) -> String {
    let descriptions: String = extensions.iter().map(XmpExtension::rdf_descriptions).collect();
    if descriptions.is_empty() {
        return xmp;
    }
    match xmp.rfind("</rdf:RDF>") {
        Some(end) => {
            let (head, tail) = xmp.split_at(end);
            format!("{head}{descriptions}{tail}")
        }
        None => xmp,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_go_inside_rdf_and_are_escaped() {
        let ext = XmpExtension {
            schema: "S".into(),
            namespace_uri: "urn:x#".into(),
            prefix: "x".into(),
            properties: vec![
                XmpProperty::text("P", "a<b", "d"),
                XmpProperty { value_type: "Integer".into(), ..XmpProperty::text("N", "2", "n") },
            ],
        };
        let xmp = add_extensions("<rdf:RDF>\n</rdf:RDF>\n".to_string(), &[ext]);
        assert!(xmp.contains("<x:P>a&lt;b</x:P>"), "{xmp}");
        assert!(xmp.contains("<pdfaSchema:prefix>x</pdfaSchema:prefix>"));
        assert!(xmp.contains("<pdfaProperty:valueType>Integer</pdfaProperty:valueType>"));
        assert!(xmp.contains("<pdfaProperty:valueType>Text</pdfaProperty:valueType>"));
        assert!(xmp.trim_end().ends_with("</rdf:RDF>"));
    }
}
