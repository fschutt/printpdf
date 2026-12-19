//! Embedded files (file attachments) of a document.
//!
//! Saving writes each file in [`PdfDocument::attachments`](crate::PdfDocument::attachments) as:
//!
//! - an embedded file stream with MIME type, size and modification date
//! - a file specification with `/AFRelationship`
//! - an entry in the `/EmbeddedFiles` name tree, which PDF viewers list
//! - an entry in the catalog `/AF` array of files associated with the document
//!
//! XMP properties that describe an attachment, such as the Factur-X properties of an
//! e-invoice, belong in [`XmpMetadata::extensions`](crate::XmpMetadata::extensions).
//! [`PdfDocument::add_einvoice_attachment`](crate::PdfDocument::add_einvoice_attachment) sets
//! both.
//!
//! PDF/A-3 is the only PDF/A part that allows arbitrary attachments; saving a PDF/A-1 or
//! PDF/A-2 document with attachments warns. Parsing reads the files of the `/EmbeddedFiles`
//! name tree.
//!
//! # Examples
//!
//! ```
//! use printpdf::*;
//!
//! let mut doc = PdfDocument::new("Report");
//! doc.pages.push(PdfPage::new(Mm(210.0), Mm(297.0), Vec::new()));
//! doc.attachments.push(FileAttachment {
//!     mime_type: "text/csv".to_string(),
//!     description: Some("The data of the charts".to_string()),
//!     relationship: AfRelationship::Data,
//!     ..FileAttachment::new("data.csv", b"year,value\n2026,42\n".to_vec())
//! });
//! let bytes = doc.save(&PdfSaveOptions::default(), &mut Vec::new());
//!
//! let parsed = PdfDocument::parse(&bytes, &PdfParseOptions::default(), &mut Vec::new()).unwrap();
//! assert_eq!(parsed.attachments[0].name, "data.csv");
//! assert_eq!(parsed.attachments[0].data, b"year,value\n2026,42\n");
//! ```

use std::collections::BTreeSet;

use lopdf::{
    Dictionary as LoDictionary, Document, Object,
    Object::{Array, Integer, Name, Reference},
    ObjectId, Stream as LoStream, StringFormat,
};
use serde_derive::{Deserialize, Serialize};

use crate::{DateTime, PdfDocument, PdfWarnMsg};

/// File embedded in the PDF.
///
/// Serialized to JSON with camelCase field names. `data` is written as a base64 string; a number
/// array is accepted on input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileAttachment {
    /// File name (`/F` and `/UF`), such as `factur-x.xml`.
    pub name: String,
    /// File content.
    #[serde(with = "base64_bytes")]
    pub data: Vec<u8>,
    /// MIME type (`/Subtype`), such as `text/xml`. Required by PDF/A-3.
    #[serde(default = "default_mime_type")]
    pub mime_type: String,
    /// Description shown by PDF viewers (`/Desc`).
    #[serde(default)]
    pub description: Option<String>,
    /// Relationship to the document (`/AFRelationship`). Required by PDF/A-3.
    #[serde(default)]
    pub relationship: AfRelationship,
    /// Modification date (`/Params /ModDate`); defaults to the modification date of the
    /// document.
    #[serde(default)]
    pub modification_date: Option<DateTime>,
}

fn default_mime_type() -> String {
    "application/octet-stream".to_string()
}

impl FileAttachment {
    /// Creates an attachment with MIME type `application/octet-stream`, relationship
    /// `Unspecified` and no description.
    pub fn new(name: &str, data: Vec<u8>) -> Self {
        Self {
            name: name.to_string(),
            data,
            mime_type: default_mime_type(),
            description: None,
            relationship: AfRelationship::Unspecified,
            modification_date: None,
        }
    }
}

/// Relationship of an embedded file to the document (`/AFRelationship`, ISO 32000-2).
///
/// Serialized to JSON in kebab-case (`"alternative"`).
#[derive(Debug, Copy, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AfRelationship {
    /// Source the document was created from.
    Source,
    /// Data that the document uses or displays.
    Data,
    /// Same content in another format, such as the XML of an e-invoice.
    Alternative,
    /// Supplementary content.
    Supplement,
    /// Unknown or other relationship.
    #[default]
    Unspecified,
}

impl AfRelationship {
    /// Returns the PDF name, such as `Alternative`.
    pub fn name(self) -> &'static str {
        match self {
            AfRelationship::Source => "Source",
            AfRelationship::Data => "Data",
            AfRelationship::Alternative => "Alternative",
            AfRelationship::Supplement => "Supplement",
            AfRelationship::Unspecified => "Unspecified",
        }
    }

    /// Parses a PDF name; unknown names return `Unspecified`.
    pub fn from_name(name: &[u8]) -> Self {
        match name {
            b"Source" => AfRelationship::Source,
            b"Data" => AfRelationship::Data,
            b"Alternative" => AfRelationship::Alternative,
            b"Supplement" => AfRelationship::Supplement,
            _ => AfRelationship::Unspecified,
        }
    }
}

/// Encodes a PDF text string, as a literal for ASCII and as UTF-16BE with BOM otherwise.
fn text_string(text: &str) -> Object {
    if text.is_ascii() {
        return Object::String(text.as_bytes().to_vec(), StringFormat::Literal);
    }
    let mut bytes = vec![0xFE, 0xFF];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    Object::String(bytes, StringFormat::Hexadecimal)
}

/// Writes the attachments of `pdf` and sets `/Names /EmbeddedFiles` and `/AF` in `catalog`.
pub(crate) fn write(pdf: &PdfDocument, doc: &mut Document, catalog: &mut LoDictionary, warnings: &mut Vec<PdfWarnMsg>) {
    if pdf.attachments.is_empty() {
        return;
    }
    let mut seen = BTreeSet::new();
    let mut entries: Vec<(&str, ObjectId)> = Vec::new();
    for attachment in &pdf.attachments {
        if !seen.insert(attachment.name.as_str()) {
            warnings.push(PdfWarnMsg::warning(
                0,
                0,
                format!("two attachments are named {:?}; viewers may show only one of them", attachment.name),
            ));
        }
        let date = attachment.modification_date.as_ref().unwrap_or(&pdf.metadata.info.modification_date);
        let mod_date = crate::utils::to_pdf_time_stamp_metadata(date);
        let size = i64::try_from(attachment.data.len()).unwrap_or(i64::MAX);
        let stream = LoStream::new(
            LoDictionary::from_iter(vec![
                ("Type", Name(b"EmbeddedFile".to_vec())),
                ("Subtype", Name(attachment.mime_type.as_bytes().to_vec())),
                (
                    "Params",
                    Object::Dictionary(LoDictionary::from_iter(vec![
                        ("Size", Integer(size)),
                        ("ModDate", Object::String(mod_date.into_bytes(), StringFormat::Literal)),
                    ])),
                ),
            ]),
            attachment.data.clone(),
        );
        let stream_id = doc.add_object(stream);
        let mut filespec = LoDictionary::from_iter(vec![
            ("Type", Name(b"Filespec".to_vec())),
            ("F", text_string(&attachment.name)),
            ("UF", text_string(&attachment.name)),
            ("AFRelationship", Name(attachment.relationship.name().as_bytes().to_vec())),
            (
                "EF",
                Object::Dictionary(LoDictionary::from_iter(vec![
                    ("F", Reference(stream_id)),
                    ("UF", Reference(stream_id)),
                ])),
            ),
        ]);
        if let Some(description) = &attachment.description {
            filespec.set("Desc", text_string(description));
        }
        entries.push((attachment.name.as_str(), doc.add_object(filespec)));
    }

    // /AF keeps the attachment order; name tree keys must be sorted.
    catalog.set("AF", Array(entries.iter().map(|(_, id)| Reference(*id)).collect()));
    let mut sorted = entries;
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    let names: Vec<Object> = sorted
        .into_iter()
        .flat_map(|(name, id)| [text_string(name), Reference(id)])
        .collect();
    let embedded = LoDictionary::from_iter(vec![("Names", Array(names))]);
    let mut name_dict = match catalog.get(b"Names") {
        Ok(Object::Dictionary(d)) => d.clone(),
        _ => LoDictionary::new(),
    };
    name_dict.set("EmbeddedFiles", Object::Dictionary(embedded));
    catalog.set("Names", Object::Dictionary(name_dict));
}

/// Maximum `/Kids` depth of the name tree that [`read`] follows.
const MAX_NAME_TREE_DEPTH: usize = 32;

/// Reads the files of the `/EmbeddedFiles` name tree of `doc`.
pub(crate) fn read(doc: &Document, warnings: &mut Vec<PdfWarnMsg>) -> Vec<FileAttachment> {
    let mut out = Vec::new();
    let Some(tree) = doc
        .catalog()
        .ok()
        .and_then(|c| c.get(b"Names").ok())
        .and_then(|n| resolve_dict(doc, n))
        .and_then(|n| n.get(b"EmbeddedFiles").ok())
        .and_then(|e| resolve_dict(doc, e))
    else {
        return out;
    };
    let mut visited = BTreeSet::new();
    walk(doc, tree, 0, &mut visited, &mut out, warnings);
    out
}

fn resolve_dict<'a>(doc: &'a Document, object: &'a Object) -> Option<&'a LoDictionary> {
    match object {
        Object::Reference(id) => doc.get_dictionary(*id).ok(),
        Object::Dictionary(d) => Some(d),
        _ => None,
    }
}

fn walk(
    doc: &Document,
    node: &LoDictionary,
    depth: usize,
    visited: &mut BTreeSet<ObjectId>,
    out: &mut Vec<FileAttachment>,
    warnings: &mut Vec<PdfWarnMsg>,
) {
    if depth > MAX_NAME_TREE_DEPTH {
        warnings.push(PdfWarnMsg::warning(0, 0, "the /EmbeddedFiles name tree is too deep; the rest is left out".to_string()));
        return;
    }
    if let Ok(Array(names)) = node.get(b"Names") {
        for pair in names.chunks(2) {
            if let [_, value] = pair {
                if let Some(attachment) = resolve_dict(doc, value).and_then(|spec| read_filespec(doc, spec, warnings)) {
                    out.push(attachment);
                }
            }
        }
    }
    if let Ok(Array(kids)) = node.get(b"Kids") {
        for kid in kids {
            if let Object::Reference(id) = kid {
                if !visited.insert(*id) {
                    continue;
                }
            }
            if let Some(kid) = resolve_dict(doc, kid) {
                walk(doc, kid, depth + 1, visited, out, warnings);
            }
        }
    }
}

fn read_filespec(doc: &Document, spec: &LoDictionary, warnings: &mut Vec<PdfWarnMsg>) -> Option<FileAttachment> {
    let text = |key: &[u8]| match spec.get(key) {
        Ok(Object::String(s, _)) => Some(crate::deserialize::decode_text_from_utf16be(s)),
        _ => None,
    };
    let name = text(b"UF").or_else(|| text(b"F")).unwrap_or_default();
    let ef = spec.get(b"EF").ok().and_then(|ef| resolve_dict(doc, ef))?;
    let stream_id = ef.get(b"UF").or_else(|_| ef.get(b"F")).ok()?.as_reference().ok()?;
    let stream = doc.get_object(stream_id).ok()?.as_stream().ok()?;
    let data = crate::deserialize::decode_stream(
        stream,
        crate::deserialize::MAX_STREAM_BYTES,
        &format!("the attachment {name:?}"),
        0,
        warnings,
    )?;
    let mime_type = match stream.dict.get(b"Subtype") {
        Ok(Object::Name(n)) => String::from_utf8_lossy(n).into_owned(),
        _ => default_mime_type(),
    };
    let modification_date = stream
        .dict
        .get(b"Params")
        .ok()
        .and_then(|p| resolve_dict(doc, p))
        .and_then(|p| p.get(b"ModDate").ok())
        .and_then(|d| match d {
            Object::String(s, _) => crate::date::parse_pdf_date(&String::from_utf8_lossy(s)).ok(),
            _ => None,
        });
    let relationship = match spec.get(b"AFRelationship") {
        Ok(Object::Name(n)) => AfRelationship::from_name(n),
        _ => AfRelationship::Unspecified,
    };
    Some(FileAttachment {
        name,
        data,
        mime_type,
        description: text(b"Desc"),
        relationship,
        modification_date,
    })
}

/// Serializes bytes as base64 and deserializes base64 or a number array.
mod base64_bytes {
    use base64::Engine;
    use serde::{de::Error, Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&base64::prelude::BASE64_STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        crate::Base64OrRaw::deserialize(d)?.decode_bytes().map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_writes_base64_and_reads_numbers() {
        let a = FileAttachment::new("a.txt", b"hi".to_vec());
        let json = serde_json::to_value(&a).unwrap();
        assert_eq!(json["data"], "aGk=");
        let back: FileAttachment = serde_json::from_str(r#"{"name":"a.txt","data":[104,105]}"#).unwrap();
        assert_eq!(back.data, b"hi");
        assert_eq!(back.mime_type, "application/octet-stream");
        assert_eq!(back.relationship, AfRelationship::Unspecified);
    }
}
