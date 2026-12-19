//! Hybrid e-invoices: a PDF/A-3 file with the structured invoice XML attached.
//!
//! An e-invoice has three independent parts:
//!
//! - The XML, built by the caller, for example with the `en16931-formats` crate. printpdf
//!   embeds it unchanged.
//! - The visible invoice, any `PdfDocument`, for example from `PdfDocument::from_html`.
//! - The PDF/A-3 metadata of the format, added by [`PdfDocument::add_einvoice_attachment`] and
//!   written by [`PdfDocument::save`].
//!
//! [`EInvoiceFormat`] selects the format and holds every value it writes:
//!
//! - [`EInvoiceFormat::FacturX`] covers ZUGFeRD 2.1+ and Factur-X 1.0 (Germany, France,
//!   Switzerland, Austria), including the XRechnung profile. [`FacturXOptions::new`] sets the
//!   values of the Factur-X 1.07 / ZUGFeRD 2.3 specification.
//! - [`EInvoiceFormat::Custom`] covers other national formats: attachment name, MIME type,
//!   relationship, an optional [`XmpExtension`] and the conformance.
//!   [`CustomEInvoice::order_x`] fills it in for Order-X orders, the order counterpart of
//!   Factur-X.
//!
//! The other PDF/A rules still apply to the document, such as embedded fonts and a CMYK output
//! intent for CMYK-only content; saving reports violations as warnings. Validate the output with
//! veraPDF and the validators of the format (Mustang and KoSIT for Factur-X and XRechnung).
//!
//! # Examples
//!
//! ```
//! use printpdf::*;
//!
//! // 1. The XML, from any generator.
//! let xml = include_bytes!("../tests/assets/einvoice/xrechnung-cii.xml").to_vec();
//! // 2. The visible invoice.
//! let mut doc = PdfDocument::new("Rechnung RE-2026-0042");
//! doc.pages.push(PdfPage::new(Mm(210.0), Mm(297.0), Vec::new()));
//! // 3. The attachment and the PDF/A-3b metadata.
//! doc.add_einvoice_attachment(xml, &EInvoiceFormat::factur_x(FacturXProfile::XRechnung)).unwrap();
//! assert_eq!(doc.metadata.info.conformance, PdfConformance::A3_2012_PDF_1_7);
//! assert_eq!(doc.attachments[0].name, "xrechnung.xml");
//!
//! let pdf = doc.save(&PdfSaveOptions::default(), &mut Vec::new());
//! assert!(pdf.starts_with(b"%PDF-1.7"));
//! ```

use serde_derive::{Deserialize, Serialize};

use crate::{AfRelationship, DateTime, FileAttachment, PdfConformance, PdfDocument, XmpExtension, XmpProperty};

/// XMP namespace of the Factur-X properties, also used by ZUGFeRD 2.1+.
pub const FACTUR_X_XMP_NAMESPACE: &str = "urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#";

/// XRechnung version that [`FacturXOptions::new`] writes as `fx:Version` for `XRECHNUNG`.
pub const XRECHNUNG_VERSION: &str = "3.0";

/// XMP namespace of the Order-X properties. Same `fx` prefix as Factur-X, without `invoice:`.
pub const ORDER_X_XMP_NAMESPACE: &str = "urn:factur-x:pdfa:CrossIndustryDocument:1p0#";

/// ZUGFeRD / Factur-X profile of the XML, written as `fx:ConformanceLevel`.
///
/// Must match the guideline in the XML (`GuidelineSpecifiedDocumentContextParameter`);
/// validators check this as rule BR-HYBRID-15.
///
/// Serialized to JSON in kebab-case (`"basic-wl"`, `"en16931"`, `"x-rechnung"`).
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FacturXProfile {
    /// `MINIMUM` profile with the invoice header only. Not a valid invoice under German tax law.
    Minimum,
    /// `BASIC WL` profile with header and totals, without lines. Not a valid invoice under German
    /// tax law.
    BasicWl,
    /// `BASIC` profile, a subset of EN 16931 with lines.
    Basic,
    /// `EN 16931` profile (`COMFORT` in ZUGFeRD 2.0), the full European core invoice.
    En16931,
    /// `EXTENDED` profile, EN 16931 plus fields beyond the core invoice.
    Extended,
    /// `XRECHNUNG` profile, an XRechnung in CII syntax (German public sector).
    XRechnung,
}

impl FacturXProfile {
    /// Value of `fx:ConformanceLevel`, such as `EN 16931` or `XRECHNUNG`.
    pub fn conformance_level(self) -> &'static str {
        match self {
            FacturXProfile::Minimum => "MINIMUM",
            FacturXProfile::BasicWl => "BASIC WL",
            FacturXProfile::Basic => "BASIC",
            FacturXProfile::En16931 => "EN 16931",
            FacturXProfile::Extended => "EXTENDED",
            FacturXProfile::XRechnung => "XRECHNUNG",
        }
    }

    /// Attachment name required by the specification.
    ///
    /// - `xrechnung.xml` for `XRECHNUNG`
    /// - `factur-x.xml` for all other profiles
    pub fn file_name(self) -> &'static str {
        match self {
            FacturXProfile::XRechnung => "xrechnung.xml",
            _ => "factur-x.xml",
        }
    }

    /// `/AFRelationship` recommended by the specification.
    ///
    /// - `Data` for `MINIMUM` and `BASIC WL`
    /// - `Alternative` for all other profiles
    pub fn default_relationship(self) -> AfRelationship {
        match self {
            FacturXProfile::Minimum | FacturXProfile::BasicWl => AfRelationship::Data,
            _ => AfRelationship::Alternative,
        }
    }

    /// Default `fx:Version`.
    ///
    /// - [`XRECHNUNG_VERSION`] for `XRECHNUNG`
    /// - `1.0`, the Factur-X XMP schema version, for all other profiles
    pub fn default_version(self) -> &'static str {
        match self {
            FacturXProfile::XRechnung => XRECHNUNG_VERSION,
            _ => "1.0",
        }
    }
}

/// Attachment and XMP values of a Factur-X / ZUGFeRD e-invoice.
///
/// [`FacturXOptions::new`] sets the values of the specification for a profile. Change a field
/// only for a newer specification version or a requirement of the receiver.
///
/// Serialized to JSON with camelCase field names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FacturXOptions {
    /// Profile of the XML (`fx:ConformanceLevel`).
    pub profile: FacturXProfile,
    /// Attachment name, also written as `fx:DocumentFileName`.
    pub file_name: String,
    /// `/AFRelationship` of the attachment.
    pub relationship: AfRelationship,
    /// Value of `fx:Version`, such as `1.0` for Factur-X or `3.0` for XRechnung.
    pub version: String,
    /// Value of `fx:DocumentType`, `INVOICE` for invoices and credit notes.
    pub document_type: String,
    /// Attachment description (`/Desc`) shown by PDF viewers.
    pub description: Option<String>,
    /// Attachment modification date (`/ModDate`); defaults to the modification date of the
    /// document.
    pub modification_date: Option<DateTime>,
}

impl FacturXOptions {
    /// Creates the options with the specification values for `profile`.
    pub fn new(profile: FacturXProfile) -> Self {
        Self {
            profile,
            file_name: profile.file_name().to_string(),
            relationship: profile.default_relationship(),
            version: profile.default_version().to_string(),
            document_type: "INVOICE".to_string(),
            description: Some(format!("{} e-invoice", profile.conformance_level())),
            modification_date: None,
        }
    }

    /// Returns the `fx` XMP properties with their extension schema.
    pub fn xmp_extension(&self) -> XmpExtension {
        let property = XmpProperty::text;
        XmpExtension {
            schema: "Factur-X PDFA Extension Schema".to_string(),
            namespace_uri: FACTUR_X_XMP_NAMESPACE.to_string(),
            prefix: "fx".to_string(),
            properties: vec![
                property("DocumentFileName", &self.file_name, "The name of the embedded XML document"),
                property(
                    "DocumentType",
                    &self.document_type,
                    "The type of the hybrid document in capital letters, e.g. INVOICE or ORDER",
                ),
                property("Version", &self.version, "The actual version of the standard applying to the embedded XML document"),
                property(
                    "ConformanceLevel",
                    self.profile.conformance_level(),
                    "The conformance level of the embedded XML document",
                ),
            ],
        }
    }
}

/// E-invoice format for [`PdfDocument::add_einvoice_attachment`].
///
/// Serialized to JSON as `{ "type": "factur-x" | "custom", "data": ... }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "kebab-case")]
pub enum EInvoiceFormat {
    /// ZUGFeRD 2.1+ / Factur-X 1.0, including XRechnung. Written as PDF/A-3b.
    FacturX(FacturXOptions),
    /// Any other format, described by its attachment, XMP extension and conformance.
    Custom(CustomEInvoice),
}

impl EInvoiceFormat {
    /// Creates a Factur-X format with the specification values for `profile`.
    pub fn factur_x(profile: FacturXProfile) -> Self {
        EInvoiceFormat::FacturX(FacturXOptions::new(profile))
    }

    /// Returns the attachment that holds `xml`.
    pub fn attachment(&self, xml: Vec<u8>) -> FileAttachment {
        match self {
            EInvoiceFormat::FacturX(o) => FileAttachment {
                name: o.file_name.clone(),
                data: xml,
                mime_type: "text/xml".to_string(),
                description: o.description.clone(),
                relationship: o.relationship,
                modification_date: o.modification_date,
            },
            EInvoiceFormat::Custom(c) => FileAttachment {
                name: c.file_name.clone(),
                data: xml,
                mime_type: c.mime_type.clone(),
                description: c.description.clone(),
                relationship: c.relationship,
                modification_date: c.modification_date,
            },
        }
    }

    /// Returns the XMP extension of the format, if it has one.
    pub fn xmp_extension(&self) -> Option<XmpExtension> {
        match self {
            EInvoiceFormat::FacturX(o) => Some(o.xmp_extension()),
            EInvoiceFormat::Custom(c) => c.xmp.clone(),
        }
    }

    /// Returns the conformance that the format requires.
    pub fn conformance(&self) -> PdfConformance {
        match self {
            EInvoiceFormat::FacturX(_) => PdfConformance::A3_2012_PDF_1_7,
            EInvoiceFormat::Custom(c) => c.conformance.clone(),
        }
    }
}

/// E-invoice format described by its attachment, XMP extension and conformance.
///
/// - [`CustomEInvoice::new`] sets PDF/A-3b, `text/xml` and `Alternative`.
/// - [`CustomEInvoice::order_x`] sets the values of Order-X.
///
/// Serialized to JSON with camelCase field names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomEInvoice {
    /// Attachment name, such as `invoice.isdoc`.
    pub file_name: String,
    /// MIME type of the attachment, such as `text/xml`.
    pub mime_type: String,
    /// `/AFRelationship` of the attachment.
    pub relationship: AfRelationship,
    /// Attachment description (`/Desc`) shown by PDF viewers.
    #[serde(default)]
    pub description: Option<String>,
    /// Attachment modification date (`/ModDate`); defaults to the modification date of the
    /// document.
    #[serde(default)]
    pub modification_date: Option<DateTime>,
    /// XMP properties that the format requires, if any.
    #[serde(default)]
    pub xmp: Option<XmpExtension>,
    /// Conformance that the format requires, usually PDF/A-3b.
    ///
    /// Serialized to JSON as its identifier, such as `"PDF/A-3:2012"` (default).
    #[serde(with = "conformance_id", default = "pdfa3")]
    pub conformance: PdfConformance,
}

fn pdfa3() -> PdfConformance {
    PdfConformance::A3_2012_PDF_1_7
}

/// Serializes a conformance as its identifier string, which keeps the standard variants
/// apart in JSON.
mod conformance_id {
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::PdfConformance;

    pub fn serialize<S: Serializer>(c: &PdfConformance, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&c.get_identifier_string())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<PdfConformance, D::Error> {
        Ok(PdfConformance::from_identifier_string(&String::deserialize(d)?))
    }
}

impl CustomEInvoice {
    /// Creates a PDF/A-3b format with a `text/xml` attachment of relationship `Alternative`.
    pub fn new(file_name: &str) -> Self {
        Self {
            file_name: file_name.to_string(),
            mime_type: "text/xml".to_string(),
            relationship: AfRelationship::Alternative,
            description: None,
            modification_date: None,
            xmp: None,
            conformance: PdfConformance::A3_2012_PDF_1_7,
        }
    }
}

/// Order-X profile of the XML, written as `fx:ConformanceLevel`.
///
/// Must match the guideline in the XML, such as `urn:order-x.eu:1p0:basic`.
///
/// Serialized to JSON in kebab-case (`"basic"`, `"comfort"`, `"extended"`).
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OrderXProfile {
    /// `BASIC` profile, the minimum for an automated order.
    Basic,
    /// `COMFORT` profile with structured parties, references and delivery data.
    Comfort,
    /// `EXTENDED` profile with fields beyond `COMFORT`.
    Extended,
}

impl OrderXProfile {
    /// Value of `fx:ConformanceLevel`, such as `BASIC`.
    pub fn conformance_level(self) -> &'static str {
        match self {
            OrderXProfile::Basic => "BASIC",
            OrderXProfile::Comfort => "COMFORT",
            OrderXProfile::Extended => "EXTENDED",
        }
    }
}

/// Order-X document type, written as `fx:DocumentType`.
///
/// Must match the `TypeCode` of the XML. Serialized to JSON in kebab-case (`"order-change"`).
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OrderXDocumentType {
    /// `ORDER`, type code 220.
    Order,
    /// `ORDER_CHANGE`, type code 230.
    OrderChange,
    /// `ORDER_RESPONSE`, type code 231.
    OrderResponse,
}

impl OrderXDocumentType {
    /// Value of `fx:DocumentType`, such as `ORDER_CHANGE`.
    pub fn name(self) -> &'static str {
        match self {
            OrderXDocumentType::Order => "ORDER",
            OrderXDocumentType::OrderChange => "ORDER_CHANGE",
            OrderXDocumentType::OrderResponse => "ORDER_RESPONSE",
        }
    }

    /// `TypeCode` of the XML (UNTDID 1001), such as `220` for an order.
    pub fn type_code(self) -> &'static str {
        match self {
            OrderXDocumentType::Order => "220",
            OrderXDocumentType::OrderChange => "230",
            OrderXDocumentType::OrderResponse => "231",
        }
    }
}

impl CustomEInvoice {
    /// Creates the format of an Order-X 1.0 order, change or response.
    ///
    /// - Attachment `order-x.xml`, `text/xml`, relationship `Alternative`, PDF/A-3b.
    /// - `fx` properties in [`ORDER_X_XMP_NAMESPACE`], `fx:Version` `1.0`.
    /// - Values as written by Mustang, the reference implementation of FeRD.
    pub fn order_x(profile: OrderXProfile, document_type: OrderXDocumentType) -> Self {
        let property = XmpProperty::text;
        let file_name = "order-x.xml";
        Self {
            description: Some(format!("Order-X {} {}", document_type.name(), profile.conformance_level())),
            xmp: Some(XmpExtension {
                schema: "Factur-X PDFA Extension Schema".to_string(),
                namespace_uri: ORDER_X_XMP_NAMESPACE.to_string(),
                prefix: "fx".to_string(),
                properties: vec![
                    property("DocumentFileName", file_name, "Name of the embedded XML Order (or related) file"),
                    property("DocumentType", document_type.name(), "ORDER, ORDER_RESPONSE, or ORDER_CHANGE"),
                    property("Version", "1.0", "The actual version of the Order-X XML schema"),
                    property(
                        "ConformanceLevel",
                        profile.conformance_level(),
                        "The selected Order-X profile completeness",
                    ),
                ],
            }),
            ..Self::new(file_name)
        }
    }
}

impl PdfDocument {
    /// Attaches `xml` as the e-invoice of the document in `format`.
    ///
    /// - Adds `xml` unchanged as a [`FileAttachment`].
    /// - Adds the XMP extension of the format to
    ///   [`XmpMetadata::extensions`](crate::XmpMetadata::extensions).
    /// - Sets the conformance of the format, PDF/A-3b for Factur-X.
    /// - Replaces an earlier e-invoice: an attachment of the same name, an extension of the same
    ///   namespace, and the attachment that the old extension names in `DocumentFileName`.
    ///
    /// See the [module docs](crate::einvoice) for the three parts of an e-invoice.
    ///
    /// # Errors
    ///
    /// Returns an error and leaves the document unchanged if `xml` is not valid UTF-8.
    pub fn add_einvoice_attachment(&mut self, xml: Vec<u8>, format: &EInvoiceFormat) -> Result<&mut Self, String> {
        if std::str::from_utf8(&xml).is_err() {
            return Err("the e-invoice XML is not UTF-8".to_string());
        }
        let attachment = format.attachment(xml);
        let mut old_files = vec![attachment.name.clone()];
        if let Some(extension) = format.xmp_extension() {
            let xmp = self.metadata.xmp.get_or_insert_with(Default::default);
            // Attachments named by the extension that this one replaces.
            old_files.extend(
                xmp.extensions
                    .iter()
                    .filter(|e| e.namespace_uri == extension.namespace_uri)
                    .flat_map(|e| e.properties.iter())
                    .filter(|p| p.name == "DocumentFileName")
                    .map(|p| p.value.clone()),
            );
            xmp.extensions.retain(|e| e.namespace_uri != extension.namespace_uri);
            xmp.extensions.push(extension);
        }
        self.attachments.retain(|a| !old_files.contains(&a.name));
        self.attachments.push(attachment);
        self.metadata.info.conformance = format.conformance();
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_follow_the_specification() {
        let xr = FacturXOptions::new(FacturXProfile::XRechnung);
        assert_eq!(xr.file_name, "xrechnung.xml");
        assert_eq!(xr.version, XRECHNUNG_VERSION);
        assert_eq!(xr.relationship, AfRelationship::Alternative);
        assert_eq!(FacturXOptions::new(FacturXProfile::En16931).file_name, "factur-x.xml");
        assert_eq!(FacturXOptions::new(FacturXProfile::BasicWl).relationship, AfRelationship::Data);
        let values: Vec<_> = xr.xmp_extension().properties.into_iter().map(|p| (p.name, p.value)).collect();
        assert!(values.contains(&("ConformanceLevel".to_string(), "XRECHNUNG".to_string())));
        assert!(values.contains(&("DocumentFileName".to_string(), "xrechnung.xml".to_string())));
    }

    #[test]
    fn a_second_einvoice_replaces_the_first() {
        let mut doc = PdfDocument::new("x");
        doc.attachments.push(FileAttachment::new("other.txt", b"x".to_vec()));
        doc.add_einvoice_attachment(b"<a/>".to_vec(), &EInvoiceFormat::factur_x(FacturXProfile::En16931)).unwrap();
        doc.add_einvoice_attachment(b"<b/>".to_vec(), &EInvoiceFormat::factur_x(FacturXProfile::XRechnung)).unwrap();
        let names: Vec<_> = doc.attachments.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["other.txt", "xrechnung.xml"]);
        assert_eq!(doc.metadata.xmp.as_ref().unwrap().extensions.len(), 1);
        assert!(doc.add_einvoice_attachment(vec![0xff], &EInvoiceFormat::factur_x(FacturXProfile::Basic)).is_err());
        assert_eq!(doc.attachments.len(), 2);
    }

    #[test]
    fn a_custom_format_writes_its_own_values() {
        let mut format = CustomEInvoice::new("invoice.isdoc");
        format.mime_type = "application/xml".to_string();
        format.conformance = PdfConformance::A3_2012_PDF_1_7;
        let mut doc = PdfDocument::new("x");
        doc.add_einvoice_attachment(b"<Invoice/>".to_vec(), &EInvoiceFormat::Custom(format)).unwrap();
        let a = &doc.attachments[0];
        assert_eq!((a.name.as_str(), a.mime_type.as_str()), ("invoice.isdoc", "application/xml"));
        assert!(doc.metadata.xmp.is_none(), "no extension, no XMP metadata added");
        let json = serde_json::to_value(EInvoiceFormat::factur_x(FacturXProfile::Basic)).unwrap();
        assert_eq!(json["type"], "factur-x");
        let custom = EInvoiceFormat::Custom(CustomEInvoice::new("invoice.isdoc"));
        let json = serde_json::to_string(&custom).unwrap();
        assert!(json.contains("\"conformance\":\"PDF/A-3:2012\""), "{json}");
        assert_eq!(serde_json::from_str::<EInvoiceFormat>(&json).unwrap(), custom);
    }

    #[test]
    fn order_x_writes_the_order_values() {
        let order = CustomEInvoice::order_x(OrderXProfile::Comfort, OrderXDocumentType::OrderResponse);
        assert_eq!((order.file_name.as_str(), order.relationship), ("order-x.xml", AfRelationship::Alternative));
        let xmp = order.xmp.as_ref().unwrap();
        let values: Vec<_> = xmp.properties.iter().map(|p| (p.name.as_str(), p.value.as_str())).collect();
        assert!(values.contains(&("DocumentType", "ORDER_RESPONSE")));
        assert!(values.contains(&("ConformanceLevel", "COMFORT")));
        assert_eq!(OrderXDocumentType::OrderChange.type_code(), "230");

        let mut doc = PdfDocument::new("x");
        doc.add_einvoice_attachment(b"<a/>".to_vec(), &EInvoiceFormat::Custom(order.clone())).unwrap();
        doc.add_einvoice_attachment(b"<b/>".to_vec(), &EInvoiceFormat::Custom(order)).unwrap();
        assert_eq!(doc.attachments.len(), 1);
        assert_eq!(doc.attachments[0].data, b"<b/>");
        assert_eq!(doc.metadata.info.conformance, PdfConformance::A3_2012_PDF_1_7);
    }
}
