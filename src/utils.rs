//! Internal helpers. Nothing in this module is public.
//!
//! It holds pseudo-random ids for the PDF `/ID` entry and PDF date strings.

use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::date::OffsetDateTime;

/// Counter that feeds [`random_number`]. File identifiers need no cryptographic security, so a
/// xorshift generator replaces a dependency on a random number crate.
static RAND_SEED: AtomicUsize = AtomicUsize::new(2100);

/// Next number of the xorshift generator. Every call advances a global counter, so the result
/// differs from call to call and is not cryptographically secure.
pub(crate) fn random_number() -> usize {
    let mut x = RAND_SEED.fetch_add(21, Ordering::SeqCst);
    #[cfg(target_pointer_width = "64")]
    {
        x ^= x << 21;
        x ^= x >> 35;
        x ^= x << 4;
        x
    }

    #[cfg(target_pointer_width = "32")]
    {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x
    }
}

/// A name token for PDF/CMap/CSS contexts: ASCII letters and digits and `.`, `-`, `+`, `_` stay,
/// every other character becomes `_` and its code point in hexadecimal. The result is safe in a
/// PDF name or string, an XML attribute and a CSS string, and distinct names stay distinct.
pub(crate) fn escape_name_token(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+') {
            out.push(c);
        } else {
            let _ = write!(out, "_{:x}", u32::from(c));
        }
    }
    out
}

/// 32 pseudo-random characters from `A` to `J` (the digits of [`random_number`], mapped to letters).
pub(crate) fn random_character_string_32() -> String {
    const MAX_CHARS: usize = 32;
    let mut final_string = String::with_capacity(MAX_CHARS);
    let mut char_pos = 0;

    'outer: while char_pos < MAX_CHARS {
        let rand = format!("{}", crate::utils::random_number());
        // The decimal digits of a number, so `to_digit` always has an answer; each pass of the
        // outer loop adds at least one character.
        for digit in rand.chars().filter_map(|ch| ch.to_digit(10)) {
            if char_pos < MAX_CHARS {
                final_string.push(u8_to_char(digit as u8));
                char_pos += 1;
            } else {
                break 'outer;
            }
        }
    }

    final_string
}

/// Formats `date` as a PDF date string such as `D:20170505150224+00'00'`. The time zone is always
/// written as UTC.
pub(crate) fn to_pdf_time_stamp_metadata(date: &OffsetDateTime) -> String {
    format!(
        "D:{:04}{:02}{:02}{:02}{:02}{:02}+00'00'",
        date.year(),
        u8::from(date.month()),
        date.day(),
        date.hour(),
        date.minute(),
        date.second(),
    )
}

/// Formats `date` as an XMP date (ISO 8601) such as `2018-09-19T10:05:05+00:00`. The XMP
/// specification does not allow the `D:` prefix of PDF dates.
pub(crate) fn to_pdf_xmp_date(date: &OffsetDateTime) -> String {
    // Since the time is in UTC, the offset is always +00:00.
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}+00:00",
        date.year(),
        // `u8`, not the `Month` enum: Month's Display ignores the `{:02}` width, so months 1 to 9
        // would have one digit, a date that veraPDF rejects.
        u8::from(date.month()),
        date.day(),
        date.hour(),
        date.minute(),
        date.second(),
    )
}

/// `0 => A`, `1 => B`, and so on
#[inline(always)]
fn u8_to_char(input: u8) -> char {
    b'A'.saturating_add(input) as char
}

#[cfg(test)]
mod tests {
    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn xmp_date_zero_pads_single_digit_month() {
        use crate::date::{Date, DateTime, Offset, Time};

        let d = DateTime::new_in_offset(
            Date {
                year: 2018,
                month: 9,
                day: 3,
            },
            Time {
                hour: 1,
                minute: 2,
                second: 3,
                millisecond: 0,
            },
            Offset {
                hours: 0,
                minutes: 0,
                seconds: 0,
                milliseconds: 0,
            },
        );
        assert_eq!(super::to_pdf_xmp_date(&d), "2018-09-03T01:02:03+00:00");
    }
}
