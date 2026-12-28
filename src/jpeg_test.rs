//! Tests for the JPEG segment parser. The test files are assembled from single segments and do not
//! contain a valid image, because the parser never decodes the image data.

use super::*;

const JFIF: &[u8] = b"JFIF\0\x01\x01\x01\0\x48\0\x48\0\0";
const SCAN: &[u8] = &[0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD0, 0x56, 0xFF, 0xD7, 0x78];

fn adobe(transform: u8) -> Vec<u8> {
    let mut payload = b"Adobe\0\x64\0\0\0\0".to_vec();
    payload.push(transform);
    payload
}

fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, marker];
    out.extend((payload.len() as u16 + 2).to_be_bytes());
    out.extend(payload);
    out
}

/// A frame header (SOF segment) for an image with 48 x 32 pixels.
fn frame(marker: u8, precision: u8, ids: &[u8]) -> Vec<u8> {
    let mut payload = vec![precision, 0, 32, 0, 48, ids.len() as u8];
    for id in ids {
        payload.extend([*id, 0x11, 0]);
    }
    segment(marker, &payload)
}

fn scan() -> Vec<u8> {
    let mut out = segment(SOS, &[1, 1, 0, 0, 63, 0]);
    out.extend(SCAN);
    out
}

fn file(segments: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0xFF, SOI];
    out.extend(segments.concat());
    out.extend([0xFF, EOI]);
    out
}

/// The segments that every JPEG file needs: quantization table, frame header, Huffman table, scan.
fn picture(ids: &[u8]) -> Vec<u8> {
    [segment(0xDB, &[7; 65]), frame(0xC0, 8, ids), segment(0xC4, &[1; 20]), scan()].concat()
}

fn color(segments: &[Vec<u8>]) -> Option<JpegColor> {
    JpegFile::parse(&file(segments)).map(|file| file.color)
}

#[test]
fn metadata_is_left_out_and_the_picture_is_untouched() {
    let picture = picture(&[1, 2, 3]);
    let with_metadata = file(&[
        segment(APP0, JFIF),
        segment(0xE1, b"Exif\0\0GPS"),
        segment(0xE1, b"http://ns.adobe.com/xap/1.0/\0<x/>"),
        segment(0xE2, b"ICC_PROFILE\0\x01\x01profile"),
        segment(0xED, b"Photoshop 3.0\0"),
        segment(APP14, &adobe(1)),
        segment(0xFE, b"a comment"),
        picture.clone(),
    ]);
    let clean = file(&[segment(APP0, JFIF), segment(APP14, &adobe(1)), picture]);
    let parsed = JpegFile::parse(&with_metadata).unwrap();
    assert_eq!(parsed.data, clean);
    assert_eq!((parsed.width, parsed.height), (48, 32));
    // A file without metadata is not changed.
    assert_eq!(JpegFile::parse(&clean).unwrap().data, clean);
}

#[test]
fn thumbnails_and_what_follows_the_picture_are_left_out() {
    let mut jfif = JFIF[..12].to_vec();
    jfif.extend([1, 1, 0xAA, 0xBB, 0xCC]);
    let mut dirty = file(&[segment(APP0, &jfif), segment(APP0, b"JFXX\0\x10"), picture(&[1])]);
    dirty.extend(b"a second picture or a video");
    let clean = file(&[segment(APP0, JFIF), picture(&[1])]);
    assert_eq!(JpegFile::parse(&dirty).unwrap().data, clean);
}

#[test]
fn metadata_between_the_scans_of_a_progressive_file_is_left_out() {
    let start = [frame(0xC2, 8, &[1, 2, 3]), scan()].concat();
    let next = [segment(0xC4, &[2; 20]), scan()].concat();
    let dirty = file(&[start.clone(), segment(0xFE, b"comment"), next.clone()]);
    assert_eq!(JpegFile::parse(&dirty).unwrap().data, file(&[start, next]));
}

#[test]
fn fill_bytes_before_a_marker_are_allowed() {
    let picture = picture(&[1]);
    let mut dirty = vec![0xFF, SOI, 0xFF, 0xFF];
    dirty.extend(&picture);
    dirty.extend([0xFF, 0xFF, 0xFF, EOI]);
    assert_eq!(JpegFile::parse(&dirty).unwrap().data, file(&[picture]));
}

#[test]
fn colors_that_every_viewer_reads_the_same_way() {
    let jfif = || segment(APP0, JFIF);
    let adobe = |transform| segment(APP14, &adobe(transform));
    let ycc = || picture(&[1, 2, 3]);
    assert_eq!(color(&[picture(&[1])]), Some(JpegColor::Grey));
    assert_eq!(color(&[ycc()]), Some(JpegColor::Rgb));
    assert_eq!(color(&[jfif(), ycc()]), Some(JpegColor::Rgb));
    assert_eq!(color(&[adobe(1), ycc()]), Some(JpegColor::Rgb));
    assert_eq!(color(&[adobe(0), ycc()]), Some(JpegColor::Rgb));
    // Contradiction: JFIF implies YCbCr, but the Adobe marker says RGB.
    assert_eq!(color(&[jfif(), adobe(0), ycc()]), None);
    // The component IDs are "RGB", but there is no Adobe marker: some decoders assume YCbCr.
    assert_eq!(color(&[picture(b"RGB")]), None);
    // CMYK, YCCK and an image with two components.
    assert_eq!(color(&[adobe(0), picture(&[1, 2, 3, 4])]), None);
    assert_eq!(color(&[adobe(2), picture(&[1, 2, 3, 4])]), None);
    assert_eq!(color(&[picture(&[1, 2])]), None);
}

#[test]
fn unusual_files_are_refused() {
    // In this order: extended with 12 bits, baseline with 12 bits, lossless, arithmetic coding,
    // extended with 8 bits.
    for frame in [
        frame(0xC1, 12, &[1]),
        frame(0xC0, 12, &[1]),
        frame(0xC3, 8, &[1]),
        frame(0xC9, 8, &[1]),
        frame(0xC1, 8, &[1]),
    ] {
        assert!(JpegFile::parse(&file(&[frame, scan()])).is_none());
    }
    // In this order: an empty file, a frame header without a scan, a scan without a frame header,
    // two frame headers, and a height of 0 (a DNL segment after the scan would define it).
    assert!(JpegFile::parse(&file(&[])).is_none());
    assert!(JpegFile::parse(&file(&[frame(0xC0, 8, &[1])])).is_none());
    assert!(JpegFile::parse(&file(&[scan()])).is_none());
    let twice = [frame(0xC0, 8, &[1]), frame(0xC0, 8, &[1]), scan()];
    assert!(JpegFile::parse(&file(&twice)).is_none());
    let no_height = segment(0xC0, &[8, 0, 0, 0, 48, 1, 1, 0x11, 0]);
    assert!(JpegFile::parse(&file(&[no_height, scan()])).is_none());
}

#[test]
fn a_file_that_is_cut_off_anywhere_is_refused() {
    let whole = file(&[segment(APP0, JFIF), segment(APP14, &adobe(1)), picture(&[1, 2, 3])]);
    assert!(JpegFile::parse(&whole).is_some());
    for end in 0..whole.len() {
        assert!(JpegFile::parse(&whole[..end]).is_none(), "cut at {end}");
    }
}

#[test]
fn damaged_bytes_do_not_panic() {
    let whole = file(&[segment(APP0, JFIF), segment(APP14, &adobe(1)), picture(&[1, 2, 3])]);
    for i in 0..whole.len() {
        for value in [0, 1, 2, 0x7F, 0xD9, 0xDA, 0xFF] {
            let mut damaged = whole.clone();
            damaged[i] = value;
            let _ = JpegFile::parse(&damaged);
        }
    }
}

/// The EXIF specification defines each orientation by the side of the upright image on which the
/// first row and the first column of the stored pixels end up. This checks the matrices against
/// that definition.
#[test]
fn the_matrix_puts_the_first_row_and_column_where_exif_says() {
    #[derive(Debug, PartialEq)]
    enum Edge {
        Top,
        Bottom,
        Left,
        Right,
    }
    use Edge::*;
    let edge = |matrix: [f32; 6], (x, y): (f32, f32)| {
        let [a, b, c, d, e, f] = matrix;
        match (a * x + c * y + e, b * x + d * y + f) {
            (x, y) if (x, y) == (0.5, 1.0) => Top,
            (x, y) if (x, y) == (0.5, 0.0) => Bottom,
            (x, y) if (x, y) == (0.0, 0.5) => Left,
            (x, y) if (x, y) == (1.0, 0.5) => Right,
            other => panic!("{other:?} is no edge"),
        }
    };
    let expected = [
        (1, Top, Left),
        (2, Top, Right),
        (3, Bottom, Right),
        (4, Bottom, Left),
        (5, Left, Top),
        (6, Right, Top),
        (7, Right, Bottom),
        (8, Left, Bottom),
    ];
    for (number, first_row, first_column) in expected {
        let orientation = ImageOrientation::from_exif(number).unwrap();
        assert_eq!(orientation.to_exif(), number);
        let matrix = orientation.unit_square_matrix();
        assert_eq!(edge(matrix, (0.5, 1.0)), first_row, "row, orientation {number}");
        assert_eq!(edge(matrix, (0.0, 0.5)), first_column, "column, orientation {number}");
    }
    assert_eq!(ImageOrientation::from_exif(0), None);
    assert_eq!(ImageOrientation::from_exif(9), None);
}
