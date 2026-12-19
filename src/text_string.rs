//! PDF text strings (ISO 32000-1, 7.9.2.2): the strings of titles, author names, field values,
//! file names and `/ActualText`.
//!
//! A text string is UTF-16BE after the byte order mark `FE FF`, UTF-8 after `EF BB BF` (PDF
//! 2.0), and PDFDocEncoding otherwise (Annex D.3). PDFDocEncoding agrees with Latin-1 except in
//! `0x18..=0x1F` (accents) and `0x7F..=0xA0` (typographic punctuation and letters).
//!
//! - [`decode`] reads any string: invalid parts become U+FFFD. Bytes without a byte order mark
//!   that are valid UTF-8 with non-ASCII characters are read as UTF-8, which some producers
//!   write.
//! - [`decode_exact`] follows the specification and gives `None` for any invalid part.
//! - [`encode`] and [`object`] write printable ASCII as it is and other text as UTF-16BE.

use lopdf::{Object, StringFormat};

/// The characters of PDFDocEncoding codes `0x18..=0x1F`.
const ACCENTS: [char; 8] = [
    '\u{02D8}', '\u{02C7}', '\u{02C6}', '\u{02D9}', '\u{02DD}', '\u{02DB}', '\u{02DA}', '\u{02DC}',
];

/// The characters of PDFDocEncoding codes `0x80..=0xA0`. `None` for the undefined `0x9F`.
const HIGH: [Option<char>; 33] = [
    Some('\u{2022}'), Some('\u{2020}'), Some('\u{2021}'), Some('\u{2026}'), // 0x80
    Some('\u{2014}'), Some('\u{2013}'), Some('\u{0192}'), Some('\u{2044}'),
    Some('\u{2039}'), Some('\u{203A}'), Some('\u{2212}'), Some('\u{2030}'), // 0x88
    Some('\u{201E}'), Some('\u{201C}'), Some('\u{201D}'), Some('\u{2018}'),
    Some('\u{2019}'), Some('\u{201A}'), Some('\u{2122}'), Some('\u{FB01}'), // 0x90
    Some('\u{FB02}'), Some('\u{0141}'), Some('\u{0152}'), Some('\u{0160}'),
    Some('\u{0178}'), Some('\u{017D}'), Some('\u{0131}'), Some('\u{0142}'), // 0x98
    Some('\u{0153}'), Some('\u{0161}'), Some('\u{017E}'), None,
    Some('\u{20AC}'), // 0xA0
];

/// The character of a PDFDocEncoding code, `None` where the encoding defines none.
pub(crate) fn pdf_doc_char(code: u8) -> Option<char> {
    match code {
        b'\t' | b'\n' | b'\r' | 0x20..=0x7E | 0xA1..=0xAC | 0xAE..=0xFF => Some(char::from(code)),
        0x18..=0x1F => ACCENTS.get(usize::from(code - 0x18)).copied(),
        0x80..=0xA0 => HIGH.get(usize::from(code - 0x80)).copied().flatten(),
        _ => None,
    }
}

/// UTF-16BE code units, with an odd last byte as `None`.
fn utf16_units(bytes: &[u8]) -> (Vec<u16>, bool) {
    let (pairs, rest) = bytes.as_chunks::<2>();
    (pairs.iter().map(|p| u16::from_be_bytes(*p)).collect(), !rest.is_empty())
}

/// The text of a PDF text string. Parts that cannot be read become U+FFFD.
pub(crate) fn decode(bytes: &[u8]) -> String {
    if let Some(utf16) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let (units, odd) = utf16_units(utf16);
        let mut text = String::from_utf16_lossy(&units);
        if odd {
            text.push(char::REPLACEMENT_CHARACTER);
        }
        return text;
    }
    if let Some(utf8) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(utf8).into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(text) if !text.is_ascii() => text.to_string(),
        _ => bytes
            .iter()
            .map(|&b| pdf_doc_char(b).unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect(),
    }
}

/// The text of a PDF text string, `None` if any part of it is not valid in its encoding.
pub(crate) fn decode_exact(bytes: &[u8]) -> Option<String> {
    if let Some(utf16) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let (units, odd) = utf16_units(utf16);
        return if odd { None } else { String::from_utf16(&units).ok() };
    }
    if let Some(utf8) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8(utf8.to_vec()).ok();
    }
    bytes.iter().map(|&b| pdf_doc_char(b)).collect()
}

/// `text` as UTF-16BE with a byte order mark.
pub(crate) fn utf16be(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len().saturating_mul(2).saturating_add(2));
    out.extend_from_slice(&[0xFE, 0xFF]);
    for unit in text.encode_utf16() {
        out.extend_from_slice(&unit.to_be_bytes());
    }
    out
}

/// Whether `text` reads the same as ASCII and as PDFDocEncoding: printable ASCII, tab, line
/// feed and carriage return.
fn is_plain(text: &str) -> bool {
    text.chars()
        .all(|c| matches!(c, ' '..='~' | '\t' | '\n' | '\r'))
}

/// `text` as the bytes of a text string: as it is when it is printable ASCII, else UTF-16BE
/// with a byte order mark.
pub(crate) fn encode(text: &str) -> Vec<u8> {
    if is_plain(text) {
        text.as_bytes().to_vec()
    } else {
        utf16be(text)
    }
}

/// `text` as a string object: a literal string when it is printable ASCII, else UTF-16BE with
/// a byte order mark as a hexadecimal string.
pub(crate) fn object(text: &str) -> Object {
    if is_plain(text) {
        Object::String(text.as_bytes().to_vec(), StringFormat::Literal)
    } else {
        Object::String(utf16be(text), StringFormat::Hexadecimal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_encodings() {
        assert_eq!(decode(&utf16be("Ünïcödé €")), "Ünïcödé €");
        assert_eq!(decode(b"\xEF\xBB\xBFgr\xC3\xBC\xC3\x9F"), "grüß");
        // PDFDocEncoding: bullet, em dash, euro, é.
        assert_eq!(decode(b"\x80 \x84 \xA0 \xE9"), "\u{2022} \u{2014} \u{20AC} \u{E9}");
        // UTF-8 without a byte order mark.
        assert_eq!(decode("Grüße".as_bytes()), "Grüße");
        assert_eq!(decode(b""), "");
    }

    #[test]
    fn invalid_parts() {
        assert_eq!(decode(b"\xFE\xFF\x00A\x00"), "A\u{FFFD}");
        assert_eq!(decode(b"\xFE\xFF\xD8\x00"), "\u{FFFD}");
        assert_eq!(decode(b"a\x9Fb\x00"), "a\u{FFFD}b\u{FFFD}");
        assert_eq!(decode_exact(b"\xFE\xFF\x00A\x00"), None);
        assert_eq!(decode_exact(b"a\x9Fb"), None);
        assert_eq!(decode_exact(b"\xAD"), None);
        assert_eq!(decode_exact(b"\x18e\x95"), Some("\u{02D8}e\u{0141}".to_string()));
        // `decode_exact` follows the specification: UTF-8 needs its byte order mark.
        assert_eq!(decode_exact("é".as_bytes()), Some("\u{C3}\u{A9}".to_string()));
    }

    #[test]
    fn encoding_reads_back() {
        for text in ["", "Plain text", "tab\there", "\u{18}", "Grüße €", "😀"] {
            assert_eq!(decode(&encode(text)), text);
            assert_eq!(decode_exact(&encode(text)).as_deref(), Some(text));
        }
        assert_eq!(encode("ab"), b"ab");
        assert_eq!(encode("\u{18}"), [0xFE, 0xFF, 0x00, 0x18]);
        assert!(matches!(object("é"), Object::String(_, StringFormat::Hexadecimal)));
    }

    #[test]
    fn every_code_of_the_table() {
        let defined = (0u8..=255).filter(|&b| pdf_doc_char(b).is_some()).count();
        // 256 codes, less 0x00..=0x17 without tab, line feed and carriage return (21), 0x7F,
        // 0x9F and 0xAD.
        assert_eq!(defined, 256 - 21 - 3);
    }
}
