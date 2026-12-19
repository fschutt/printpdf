//! Hybrid e-invoices: ZUGFeRD 2.x, Factur-X 1.0 and XRechnung in a PDF/A-3b file.
//!
//! A hybrid e-invoice is a PDF that people read and an XML invoice inside it that software
//! reads. The XML is a UN/CEFACT Cross Industry Invoice (CII). ZUGFeRD 2.1 and later and
//! Factur-X 1.0 are the same format (the German and French names). XRechnung is the German
//! public-sector profile of EN 16931; in a PDF it is the ZUGFeRD profile `XRECHNUNG`.
//!
//! The three parts are separate:
//!
//! 1. The XML: printpdf neither writes nor checks it. Build it with a crate such as
//!    `en16931-formats` or with your own templates.
//! 2. The visible invoice: any document, from [`PdfDocument::from_html`] or drawn by hand. Its
//!    layout is up to you.
//! 3. [`PdfDocument::add_einvoice_attachment`] adds the XML to the document as the standards ask,
//!    and [`PdfDocument::save`] writes it:
//!    - the conformance becomes PDF/A-3b (ISO 19005-3), which the standards require,
//!    - the XML becomes a [`FileAttachment`] named `factur-x.xml` (`xrechnung.xml` for the
//!      profile `XRECHNUNG`), MIME type `text/xml`, with the `/AFRelationship` of the profile,
//!    - the Factur-X XMP properties (`fx:DocumentType`, `fx:DocumentFileName`, `fx:Version`,
//!      `fx:ConformanceLevel`) become an [`XmpExtension`] of the document (see [`crate::xmp`]).
//!
//! Every value is in [`EInvoiceOptions`]; [`EInvoiceOptions::new`] fills in what the Factur-X
//! 1.07 / ZUGFeRD 2.3 specification asks for. Everything else that PDF/A asks of the document
//! still applies: embedded fonts (replace the built-in fonts, or enable `include_base_fonts`),
//! the output intent ([`PdfDocumentInfo::output_intent`](crate::PdfDocumentInfo::output_intent)
//! for a CMYK-only document), no transparency problems. Saving reports those as warnings.
//!
//! Validate the result with veraPDF, Mustang and the KoSIT validator
//! (`scripts/validate-einvoice.sh` in the repository).
//!
//! # Examples
//!
//! ```
//! use printpdf::*;
//!
//! // 1. The XML, from wherever it comes from.
//! let xml = include_bytes!("../tests/assets/einvoice/xrechnung-cii.xml").to_vec();
//! // 2. The visible invoice.
//! let mut doc = PdfDocument::new("Rechnung RE-2026-0042");
//! doc.pages.push(PdfPage::new(Mm(210.0), Mm(297.0), Vec::new()));
//! // 3. The attachment and the metadata.
//! doc.add_einvoice_attachment(xml, &EInvoiceOptions::new(EInvoiceProfile::XRechnung)).unwrap();
//! assert_eq!(doc.metadata.info.conformance, PdfConformance::A3_2012_PDF_1_7);
//! assert_eq!(doc.attachments[0].name, "xrechnung.xml");
//!
//! let pdf = doc.save(&PdfSaveOptions::default(), &mut Vec::new());
//! assert!(pdf.starts_with(b"%PDF-1.7"));
//! ```

use serde_derive::{Deserialize, Serialize};

use crate::{AfRelationship, DateTime, FileAttachment, PdfConformance, PdfDocument, XmpExtension, XmpProperty};

/// The XMP namespace of the Factur-X properties. ZUGFeRD 2.1 and later use the same one.
pub const FACTUR_X_XMP_NAMESPACE: &str = "urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#";

/// The XRechnung version that [`EInvoiceOptions::new`] writes as `fx:Version` for the profile
/// `XRECHNUNG`. The KoSIT validator configuration of 2026-08-31 checks XRechnung 3.0.2.
pub const XRECHNUNG_VERSION: &str = "3.0";

/// The ZUGFeRD / Factur-X profile of the XML, written as `fx:ConformanceLevel`.
///
/// The profile must be the one that the XML names in its guideline
/// (`GuidelineSpecifiedDocumentContextParameter`): validators compare the two
/// (rule BR-HYBRID-15 of the Factur-X specification).
///
/// Serialized to JSON in kebab-case (`"basic-wl"`, `"en16931"`, `"x-rechnung"`).
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EInvoiceProfile {
    /// `MINIMUM`: the header of the invoice only. Not an invoice under German tax law.
    Minimum,
    /// `BASIC WL`: header and totals, without lines. Not an invoice under German tax law.
    BasicWl,
    /// `BASIC`: a subset of EN 16931 with lines.
    Basic,
    /// `EN 16931` (called `COMFORT` in ZUGFeRD 2.0): the full European core invoice.
    En16931,
    /// `EXTENDED`: EN 16931 with fields beyond the core invoice.
    Extended,
    /// `XRECHNUNG`: the German public-sector profile of EN 16931 (the XML is an XRechnung in
    /// CII syntax).
    XRechnung,
}

impl EInvoiceProfile {
    /// The value of `fx:ConformanceLevel`, such as `EN 16931` or `XRECHNUNG`.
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

    /// The name of the embedded file that the specification fixes: `xrechnung.xml` for
    /// `XRECHNUNG`, `factur-x.xml` for the others.
    pub fn file_name(self) -> &'static str {
        match self {
            EInvoiceProfile::XRechnung => "xrechnung.xml",
            _ => "factur-x.xml",
        }
    }

    /// The `/AFRelationship` of the specification: `Data` for `MINIMUM` and `BASIC WL`, which
    /// are no complete invoices, `Alternative` for the others.
    pub fn default_relationship(self) -> AfRelationship {
        match self {
            EInvoiceProfile::Minimum | EInvoiceProfile::BasicWl => AfRelationship::Data,
            _ => AfRelationship::Alternative,
        }
    }

    /// The `fx:Version`: `1.0` (the version of the Factur-X XMP schema) for the Factur-X
    /// profiles and [`XRECHNUNG_VERSION`] for `XRECHNUNG`.
    pub fn default_version(self) -> &'static str {
        match self {
            EInvoiceProfile::XRechnung => XRECHNUNG_VERSION,
            _ => "1.0",
        }
    }
}

/// How [`PdfDocument::add_einvoice_attachment`] declares the XML. [`EInvoiceOptions::new`] gives
/// the values of the specification for a profile; change a field only to follow a newer version
/// of it or a requirement of the receiver.
///
/// Serialized to JSON with camelCase field names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EInvoiceOptions {
    /// The profile that the XML follows (`fx:ConformanceLevel`).
    pub profile: EInvoiceProfile,
    /// The attachment name and `fx:DocumentFileName`.
    pub file_name: String,
    /// `/AFRelationship` of the attachment.
    pub relationship: AfRelationship,
    /// `fx:Version`: `1.0` for Factur-X, the XRechnung version (such as `3.0`) for `XRECHNUNG`.
    pub version: String,
    /// `fx:DocumentType`: `INVOICE` (credit notes are invoices too), or `ORDER` and others for
    /// Order-X.
    pub document_type: String,
    /// `/Desc` of the attachment, shown by viewers.
    pub description: Option<String>,
    /// `/ModDate` of the attachment. `None` takes the modification date of the document.
    pub modification_date: Option<DateTime>,
}

impl EInvoiceOptions {
    /// The values that the specification gives for `profile`.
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

    /// The Factur-X XMP properties and their extension schema.
    pub fn xmp_extension(&self) -> XmpExtension {
        let property = |name: &str, value: &str, description: &str| XmpProperty {
            name: name.to_string(),
            value: value.to_string(),
            description: description.to_string(),
        };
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
    /// Adds `xml` as the e-invoice of the document and sets the conformance to PDF/A-3b. See the
    /// [module docs](crate::invoice).
    ///
    /// The XML becomes a [`FileAttachment`], and [`EInvoiceOptions::xmp_extension`] goes into
    /// [`XmpMetadata::extensions`](crate::XmpMetadata::extensions). The XML is not changed and not
    /// checked beyond being UTF-8. An e-invoice that the document already has (the Factur-X
    /// extension and the attachment it names) is replaced, so a document has at most one.
    ///
    /// # Errors
    ///
    /// Returns a message, and changes nothing, when `xml` is not UTF-8.
    pub fn add_einvoice_attachment(&mut self, xml: Vec<u8>, options: &EInvoiceOptions) -> Result<&mut Self, String> {
        if std::str::from_utf8(&xml).is_err() {
            return Err("the e-invoice XML is not UTF-8".to_string());
        }
        let xmp = self.metadata.xmp.get_or_insert_with(Default::default);
        // The file that an earlier e-invoice named, which goes with it.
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
