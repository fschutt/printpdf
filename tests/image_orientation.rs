//! The EXIF orientation of photos. A phone stores a picture as the sensor sees it and writes into
//! the file how to turn it.

#![cfg(all(feature = "images", feature = "jpeg"))]

use lopdf::{dictionary, Document, Object, Stream};
use printpdf::*;

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WHITE: [u8; 3] = [255, 255, 255];

/// A 48 x 32 picture as a JPEG file: red and green above blue and white.
fn jpeg() -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..32 {
        for x in 0..48 {
            pixels.extend(match (x < 24, y < 16) {
                (true, true) => RED,
                (false, true) => GREEN,
                (true, false) => BLUE,
                (false, false) => WHITE,
            });
        }
    }
    let image = RawImage {
        pixels: RawImageData::U8(pixels),
        width: 48,
        height: 32,
        data_format: RawImageFormat::RGB8,
        tag: Vec::new(),
    };
    image.encode_to_bytes(&[OutputImageFormat::Jpeg]).unwrap().0
}

/// Puts an EXIF segment with this orientation behind the start marker of a JPEG file.
fn with_orientation(jpeg: &[u8], orientation: u8) -> Vec<u8> {
    let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08".to_vec();
    exif.extend([0, 1]); // one entry
    exif.extend([0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, orientation, 0, 0]);
    exif.extend([0, 0, 0, 0]); // no further directory

    let mut out = jpeg[..2].to_vec();
    out.extend([0xff, 0xe1]);
    out.extend((exif.len() as u16 + 2).to_be_bytes());
    out.extend(exif);
    out.extend(&jpeg[2..]);
    out
}

/// The colors in the middle of the four quarters: top left, top right, bottom left, bottom right.
fn quarters(image: &RawImage) -> [[u8; 3]; 4] {
    let RawImageData::U8(pixels) = &image.pixels else {
        panic!("not an 8-bit image");
    };
    let (w, h) = (image.width, image.height);
    assert_eq!(pixels.len(), w * h * 3);
    [(1, 1), (3, 1), (1, 3), (3, 3)].map(|(x, y)| {
        let i = (h * y / 4 * w + w * x / 4) * 3;
        // JPEG is lossy
        [0, 1, 2].map(|c| if pixels[i + c] > 127 { 255 } else { 0 })
    })
}

#[test]
fn decoded_photos_are_upright() {
    let jpeg = jpeg();
    let expected = [
        (1, (48, 32), [RED, GREEN, BLUE, WHITE]),
        (2, (48, 32), [GREEN, RED, WHITE, BLUE]),
        (3, (48, 32), [WHITE, BLUE, GREEN, RED]),
        (4, (48, 32), [BLUE, WHITE, RED, GREEN]),
        (5, (32, 48), [RED, BLUE, GREEN, WHITE]),
        (6, (32, 48), [BLUE, RED, WHITE, GREEN]),
        (7, (32, 48), [WHITE, GREEN, BLUE, RED]),
        (8, (32, 48), [GREEN, WHITE, RED, BLUE]),
        // not an orientation
        (0, (48, 32), [RED, GREEN, BLUE, WHITE]),
        (9, (48, 32), [RED, GREEN, BLUE, WHITE]),
    ];
    for (orientation, size, colors) in expected {
        let file = with_orientation(&jpeg, orientation);
        let image = RawImage::decode_from_bytes(&file, &mut Vec::new()).unwrap();
        assert_eq!((image.width, image.height), size, "orientation {orientation}");
        assert_eq!(quarters(&image), colors, "orientation {orientation}");
    }
}

/// PDF viewers draw the pixels of a JPEG stream as they are stored, so reading a PDF must not
/// turn them.
#[test]
fn a_jpeg_inside_a_pdf_keeps_its_stored_pixels() {
    let mut doc = Document::with_version("1.4");
    let image = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject",
            "Subtype" => "Image",
            "Width" => 48,
            "Height" => 32,
            "ColorSpace" => "DeviceRGB",
            "BitsPerComponent" => 8,
            "Filter" => "DCTDecode",
        },
        with_orientation(&jpeg(), 6),
    ));
    let content = doc.add_object(Stream::new(
        dictionary! {},
        b"q 48 0 0 32 0 0 cm /Im1 Do Q".to_vec(),
    ));
    let pages = doc.new_object_id();
    let page = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages,
        "MediaBox" => vec![0.into(), 0.into(), 48.into(), 32.into()],
        "Resources" => dictionary! { "XObject" => dictionary! { "Im1" => image } },
        "Contents" => content,
    });
    doc.objects.insert(
        pages,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => vec![page.into()],
            "Count" => 1,
        }),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();

    let parsed =
        PdfDocument::parse(&bytes, &PdfParseOptions::default(), &mut Vec::new()).unwrap();
    let images: Vec<&RawImage> = parsed
        .resources
        .xobjects
        .map
        .values()
        .filter_map(|xobject| match xobject {
            XObject::Image(image) => Some(image),
            _ => None,
        })
        .collect();
    assert_eq!(images.len(), 1);
    assert_eq!((images[0].width, images[0].height), (48, 32));
    assert_eq!(quarters(images[0]), [RED, GREEN, BLUE, WHITE]);
}
