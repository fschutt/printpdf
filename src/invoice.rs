//! Hybrid e-invoices in the ZUGFeRD 2.x, Factur-X 1.0 and XRechnung formats.
//!
//! A hybrid e-invoice is a PDF/A-3b file with a UN/CEFACT Cross Industry Invoice (CII) XML
//! attached. ZUGFeRD 2.1+ and Factur-X 1.0 are the same format. XRechnung is the German
//! public-sector profile of EN 16931 and uses the ZUGFeRD profile `XRECHNUNG`.
//!
//! An e-invoice has three independent parts:
//!
//! - The XML, built by the caller, for example with the `en16931-formats` crate. printpdf
//!   embeds it unchanged.
//! - The visible invoice, any `PdfDocument`, for example from [`PdfDocument::from_html`].
//! - The PDF/A-3b metadata, added by [`PdfDocument::add_einvoice_attachment`] and written by
//!   [`PdfDocument::save`].
//!
//! `add_einvoice_attachment` makes these changes to the document:
//!
//! - Sets the conformance to PDF/A-3b (ISO 19005-3).
//! - Adds the XML as a [`FileAttachment`] named `factur-x.xml` (`xrechnung.xml` for
//!   `XRECHNUNG`) with MIME type `text/xml` and the `/AFRelationship` of the profile.
//! - Adds the Factur-X properties `fx:DocumentType`, `fx:DocumentFileName`, `fx:Version` and
//!   `fx:ConformanceLevel` as an [`XmpExtension`].
//!
//! [`EInvoiceOptions`] holds every value, and [`EInvoiceOptions::new`] sets the values of the
//! Factur-X 1.07 / ZUGFeRD 2.3 specification. The other PDF/A rules still apply to the document,
//! such as embedded fonts and a CMYK output intent for CMYK-only content; saving reports
//! violations as warnings. Validate the output with veraPDF, Mustang and the KoSIT validator.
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
//! doc.add_einvoice_attachment(xml, &EInvoiceOptions::new(EInvoiceProfile::XRechnung)).unwrap();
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

/// XRechnung version that [`EInvoiceOptions::new`] writes as `fx:Version` for `XRECHNUNG`.
pub const XRECHNUNG_VERSION: &str = "3.0";

/// ZUGFeRD / Factur-X profile of the XML, written as `fx:ConformanceLevel`.
///
/// Must match the guideline in the XML (`GuidelineSpecifiedDocumentContextParameter`);
/// validators check this as rule BR-HYBRID-15.
///
/// Serialized to JSON in kebab-case (`"basic-wl"`, `"en16931"`, `"x-rechnung"`).
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EInvoiceProfile {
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

impl EInvoiceProfile {
    /// Value of `fx:ConformanceLevel`, such as `EN 16931` or `XRECHNUNG`.
    pub fn conformance_level(self) -> &'static str {
        match self {
            EInvoiceProfile::Minimum => "MINIMUM",
            EInvoiceProfile::BasicWl => "BASIC WL",
            EInvoiceProfile::Basic => "BASIC",
            EInvoiceProfile::En16931 => "EN 16931",
            EInvoiceProfile::Extended => "EXTENDED",
            EInvoiceProfile::XRechnung => "XRECHNUNG",
        }
    }

    /// Attachment name required by the specification.
    ///
    /// - `xrechnung.xml` for `XRECHNUNG`
    /// - `factur-x.xml` for all other profiles
    pub fn file_name(self) -> &'static str {
        match self {
            EInvoiceProfile::XRechnung => "xrechnung.xml",
            _ => "factur-x.xml",
        }
    }

    /// `/AFRelationship` recommended by the specification.
    ///
    /// - `Data` for `MINIMUM` and `BASIC WL`
    /// - `Alternative` for all other profiles
    pub fn default_relationship(self) -> AfRelationship {
        match self {
            EInvoiceProfile::Minimum | EInvoiceProfile::BasicWl => AfRelationship::Data,
            _ => AfRelationship::Alternative,
        }
    }

    /// Default `fx:Version`.
    ///
    /// - [`XRECHNUNG_VERSION`] for `XRECHNUNG`
    /// - `1.0`, the Factur-X XMP schema version, for all other profiles
    pub fn default_version(self) -> &'static str {
        match self {
            EInvoiceProfile::XRechnung => XRECHNUNG_VERSION,
            _ => "1.0",
        }
    }
}

/// Attachment and XMP values that [`PdfDocument::add_einvoice_attachment`] writes.
///
/// [`EInvoiceOptions::new`] sets the values of the specification for a profile. Change a field
/// only for a newer specification version or a requirement of the receiver.
///
/// Serialized to JSON with camelCase field names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EInvoiceOptions {
    /// Profile of the XML (`fx:ConformanceLevel`).
    pub profile: EInvoiceProfile,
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

impl EInvoiceOptions {
    /// Creates the options with the specification values for `profile`.
    pub fn new(profile: EInvoiceProfile) -> Self {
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

    /// Returns the Factur-X XMP properties with their extension schema.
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

impl PdfDocument {
    /// Attaches `xml` as the e-invoice of the document and sets the conformance to PDF/A-3b.
    ///
    /// - Adds `xml` unchanged as a [`FileAttachment`].
    /// - Adds [`EInvoiceOptions::xmp_extension`] to
    ///   [`XmpMetadata::extensions`](crate::XmpMetadata::extensions).
    /// - Replaces an earlier e-invoice (its Factur-X extension and its attachment).
    ///
    /// See the [module docs](crate::invoice) for the three parts of an e-invoice.
    ///
    /// # Errors
    ///
    /// Returns an error and leaves the document unchanged if `xml` is not valid UTF-8.
    pub fn add_einvoice_attachment(&mut self, xml: Vec<u8>, options: &EInvoiceOptions) -> Result<&mut Self, String> {
        if std::str::from_utf8(&xml).is_err() {
            return Err("the e-invoice XML is not UTF-8".to_string());
        }
        let xmp = self.metadata.xmp.get_or_insert_with(Default::default);
        // Attachment of an earlier e-invoice, removed together with its extension.
        let old_file = xmp
            .extensions
            .iter()
            .filter(|e| e.namespace_uri == FACTUR_X_XMP_NAMESPACE)
            .flat_map(|e| e.properties.iter())
            .find(|p| p.name == "DocumentFileName")
            .map(|p| p.value.clone());
        xmp.extensions.retain(|e| e.namespace_uri != FACTUR_X_XMP_NAMESPACE);
        xmp.extensions.push(options.xmp_extension());
        self.attachments
            .retain(|a| a.name != options.file_name && Some(&a.name) != old_file.as_ref());
        self.attachments.push(FileAttachment {
            name: options.file_name.clone(),
            data: xml,
            mime_type: "text/xml".to_string(),
            description: options.description.clone(),
            relationship: options.relationship,
            modification_date: options.modification_date,
        });
        self.metadata.info.conformance = PdfConformance::A3_2012_PDF_1_7;
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_follow_the_specification() {
        let xr = EInvoiceOptions::new(EInvoiceProfile::XRechnung);
        assert_eq!(xr.file_name, "xrechnung.xml");
        assert_eq!(xr.version, XRECHNUNG_VERSION);
        assert_eq!(xr.relationship, AfRelationship::Alternative);
        assert_eq!(EInvoiceOptions::new(EInvoiceProfile::En16931).file_name, "factur-x.xml");
        assert_eq!(EInvoiceOptions::new(EInvoiceProfile::BasicWl).relationship, AfRelationship::Data);
        let values: Vec<_> = xr.xmp_extension().properties.into_iter().map(|p| (p.name, p.value)).collect();
        assert!(values.contains(&("ConformanceLevel".to_string(), "XRECHNUNG".to_string())));
        assert!(values.contains(&("DocumentFileName".to_string(), "xrechnung.xml".to_string())));
    }

    #[test]
    fn a_second_einvoice_replaces_the_first() {
        let mut doc = PdfDocument::new("x");
        doc.attachments.push(FileAttachment::new("other.txt", b"x".to_vec()));
        doc.add_einvoice_attachment(b"<a/>".to_vec(), &EInvoiceOptions::new(EInvoiceProfile::En16931)).unwrap();
        doc.add_einvoice_attachment(b"<b/>".to_vec(), &EInvoiceOptions::new(EInvoiceProfile::XRechnung)).unwrap();
        let names: Vec<_> = doc.attachments.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["other.txt", "xrechnung.xml"]);
        assert_eq!(doc.metadata.xmp.as_ref().unwrap().extensions.len(), 1);
        assert!(doc.add_einvoice_attachment(vec![0xff], &EInvoiceOptions::new(EInvoiceProfile::Basic)).is_err());
        assert_eq!(doc.attachments.len(), 2);
    }
}
