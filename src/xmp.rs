//! XMP extensions: properties in a namespace that the XMP standard does not define.
//!
//! PDF/A allows such a property only together with an extension schema in the same XMP packet
//! that names its namespace, prefix, value type and meaning (ISO 19005-1, 6.7.8, and the same in
//! parts 2 and 3). An [`XmpExtension`] in [`XmpMetadata::extensions`](crate::XmpMetadata::extensions)
//! is written as both: the schema description and the values. Saving writes them only when the
//! conformance writes XMP metadata (the PDF/A and most PDF/X variants).
//!
//! The Factur-X / ZUGFeRD properties of an e-invoice are one such extension
//! (`EInvoiceOptions::xmp_extension`, feature `invoices`).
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
//!     properties: vec![XmpProperty {
//!         name: "RecordId".to_string(),
//!         value: "A-2026-17".to_string(),
//!         description: "The id of the record in the archive".to_string(),
//!     }],
//! });
//! let bytes = doc.save(&PdfSaveOptions::default(), &mut Vec::new());
//! let text = String::from_utf8_lossy(&bytes);
//! assert!(text.contains("<arc:RecordId>A-2026-17</arc:RecordId>"));
//! ```

use serde_derive::{Deserialize, Serialize};

/// Properties in a namespace of their own, written into the XMP metadata of the document
/// together with the PDF/A extension schema that declares them (ISO 19005-1, 6.7.8).
///
/// Set them in [`XmpMetadata::extensions`](crate::XmpMetadata::extensions).
///
/// Every property has the value type `Text` and the category `external`.
///
/// Serialized to JSON with camelCase field names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XmpExtension {
    /// The name of the schema, such as `Factur-X PDFA Extension Schema`.
    pub schema: String,
    /// The namespace URI, such as `urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#`.
    pub namespace_uri: String,
    /// The namespace prefix, such as `fx`.
    pub prefix: String,
    /// The properties and their values.
    pub properties: Vec<XmpProperty>,
}

/// One property of an [`XmpExtension`].
///
/// Serialized to JSON with camelCase field names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct XmpProperty {
    /// The name without prefix, such as `ConformanceLevel`.
    pub name: String,
    /// The value.
    pub value: String,
    /// What the property means, for the extension schema.
    pub description: String,
}

impl XmpExtension {
    /// The two `rdf:Description` elements: the extension schema and the values.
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
                        <pdfaProperty:valueType>Text</pdfaProperty:valueType>
                        <pdfaProperty:category>external</pdfaProperty:category>
                        <pdfaProperty:description>{}</pdfaProperty:description>
                     </rdf:li>",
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

/// `xmp` with the descriptions of `extensions` added before `</rdf:RDF>`.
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
            properties: vec![XmpProperty { name: "P".into(), value: "a<b".into(), description: "d".into() }],
        };
        let xmp = add_extensions("<rdf:RDF>\n</rdf:RDF>\n".to_string(), &[ext]);
        assert!(xmp.contains("<x:P>a&lt;b</x:P>"), "{xmp}");
        assert!(xmp.contains("<pdfaSchema:prefix>x</pdfaSchema:prefix>"));
        assert!(xmp.trim_end().ends_with("</rdf:RDF>"));
    }
}
