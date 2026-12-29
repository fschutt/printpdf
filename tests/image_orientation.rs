//! Tests for the EXIF orientation of photos. Phones store the pixels in the order in which the
//! sensor reads them. The EXIF orientation tells how to rotate or mirror them to get the upright
//! image.

#![cfg(all(feature = "images", feature = "jpeg"))]

use lopdf::{dictionary, Document, Object, Stream};
use printpdf::*;

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WHITE: [u8; 3] = [255, 255, 255];

/// A JPEG file with 48 x 32 pixels. The upper half is red (left) and green (right), the lower half
/// is blue (left) and white (right).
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
        jpeg: None,
        interpolate: false,
    };
    image.encode_to_bytes(&[OutputImageFormat::Jpeg]).unwrap().0
}

/// Inserts an EXIF segment with this orientation right after the start marker of a JPEG file.
fn with_orientation(jpeg: &[u8], orientation: u8) -> Vec<u8> {
    let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08".to_vec();
    exif.extend([0, 1]); // number of entries
    exif.extend([0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, orientation, 0, 0]);
    exif.extend([0, 0, 0, 0]); // offset of the next directory: none

    let mut out = jpeg[..2].to_vec();
    out.extend([0xff, 0xe1]);
    out.extend((exif.len() as u16 + 2).to_be_bytes());
    out.extend(exif);
    out.extend(&jpeg[2..]);
    out
}

/// The colors at the centers of the four quarters of the image, in the order top left, top right,
/// bottom left, bottom right.
fn quarters(image: &RawImage) -> [[u8; 3]; 4] {
    let RawImageData::U8(pixels) = &image.pixels else {
        panic!("not an 8-bit image");
    };
    let (w, h) = (image.width, image.height);
    assert_eq!(pixels.len(), w * h * 3);
    [(1, 1), (3, 1), (1, 3), (3, 3)].map(|(x, y)| {
        let i = (h * y / 4 * w + w * x / 4) * 3;
        // JPEG is lossy, so round each channel to 0 or 255.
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
        // Invalid EXIF values are ignored.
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

/// PDF viewers ignore the EXIF orientation of a JPEG stream, so the PDF parser has to ignore it,
/// too.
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

/// Returns the colors that a PDF viewer would display for a PDF created by [`pdf_with`], which draws
/// one image into a square of 96 x 96 pt at (100, 200).
///
/// Takes the pixels of the image stream and applies the matrix (`cm`) that precedes the `Do`
/// operator. The colors are those at the centers of the four quarters of the square, in the same
/// order as in [`quarters`].
fn painted_quarters(pdf: &[u8]) -> [[u8; 3]; 4] {
    let doc = Document::load_mem(pdf).unwrap();
    let page = *doc.get_pages().get(&1).unwrap();
    let content = doc.get_and_decode_page_content(page).unwrap();
    let at = content.operations.iter().position(|op| op.operator == "Do").unwrap();
    let cm = &content.operations[at - 1];
    assert_eq!(cm.operator, "cm");
    let m: Vec<f32> = cm.operands.iter().map(|n| n.as_float().unwrap() as f32).collect();
    let det = m[0] * m[3] - m[1] * m[2];

    let image = the_image(&doc);
    let stored = decode_stored(image);
    let RawImageData::U8(pixels) = &stored.pixels else {
        panic!("not an 8-bit image");
    };
    [(1, 3), (3, 3), (1, 1), (3, 1)].map(|(x, y)| {
        // Apply the inverse matrix to get from the page to the unit square of the image.
        let (x, y) = (100.0 + 24.0 * x as f32 - m[4], 200.0 + 24.0 * y as f32 - m[5]);
        let u = (m[3] * x - m[2] * y) / det;
        let v = (m[0] * y - m[1] * x) / det;
        assert!((0.0..1.0).contains(&u) && (0.0..1.0).contains(&v), "({u}, {v}) is outside");
        let column = (u * stored.width as f32) as usize;
        let row = ((1.0 - v) * stored.height as f32) as usize;
        let i = (row * stored.width + column) * 3;
        [0, 1, 2].map(|c| if pixels[i + c] > 127 { 255 } else { 0 })
    })
}

fn the_image(doc: &Document) -> &Stream {
    let mut images = doc.objects.values().filter_map(|o| o.as_stream().ok()).filter(|s| {
        s.dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Image")
    });
    let image = images.next().expect("an image");
    assert!(images.next().is_none(), "only one image");
    image
}

/// Decodes an image stream (JPEG or Flate) without applying any orientation.
fn decode_stored(image: &Stream) -> RawImage {
    let int = |key: &[u8]| image.dict.get(key).unwrap().as_i64().unwrap() as usize;
    let decoded = if image.dict.get(b"Filter").unwrap().as_name().unwrap() == b"DCTDecode" {
        assert!(!image.content.windows(4).any(|w| w == b"Exif"));
        RawImage::decode_from_bytes(&image.content, &mut Vec::new()).unwrap()
    } else {
        RawImage {
            pixels: RawImageData::U8(image.decompressed_content().unwrap()),
            width: int(b"Width"),
            height: int(b"Height"),
            data_format: RawImageFormat::RGB8,
            tag: Vec::new(),
            jpeg: None,
            interpolate: false,
        }
    };
    assert_eq!((decoded.width, decoded.height), (int(b"Width"), int(b"Height")));
    decoded
}

/// A PDF that draws `image` at (100, 200), stretched to a square of 96 x 96 pt.
fn pdf_with(image: &RawImage, optimization: Option<ImageOptimizationOptions>) -> Vec<u8> {
    let mut doc = PdfDocument::new("orientation");
    let id = doc.add_image(image);
    let transform = XObjectTransform {
        dpi: Some(72.0),
        scale_x: Some(96.0 / image.width as f32),
        scale_y: Some(96.0 / image.height as f32),
        translate_x: Some(Pt(100.0)),
        translate_y: Some(Pt(200.0)),
        ..Default::default()
    };
    let page = PdfPage::new(Mm(210.0), Mm(297.0), vec![Op::UseXobject { id, transform }]);
    let options = PdfSaveOptions { image_optimization: optimization, ..Default::default() };
    doc.with_pages(vec![page]).save(&options, &mut Vec::new())
}

#[test]
fn every_orientation_is_painted_upright() {
    let jpeg = jpeg();
    let expected = [
        (1, [RED, GREEN, BLUE, WHITE]),
        (2, [GREEN, RED, WHITE, BLUE]),
        (3, [WHITE, BLUE, GREEN, RED]),
        (4, [BLUE, WHITE, RED, GREEN]),
        (5, [RED, BLUE, GREEN, WHITE]),
        (6, [BLUE, RED, WHITE, GREEN]),
        (7, [WHITE, GREEN, BLUE, RED]),
        (8, [GREEN, WHITE, RED, BLUE]),
        (0, [RED, GREEN, BLUE, WHITE]),
        (9, [RED, GREEN, BLUE, WHITE]),
    ];
    for (orientation, colors) in expected {
        let file = with_orientation(&jpeg, orientation);
        let image = RawImage::decode_from_bytes(&file, &mut Vec::new()).unwrap();

        // The JPEG file is embedded unchanged, and the matrix makes it upright.
        let pdf = pdf_with(&image, Some(ImageOptimizationOptions::default()));
        let doc = Document::load_mem(&pdf).unwrap();
        assert_eq!(the_image(&doc).content, jpeg, "orientation {orientation}");
        assert_eq!(painted_quarters(&pdf), colors, "orientation {orientation}");

        // The image is encoded from its pixels, which are already upright.
        let flate = ImageOptimizationOptions {
            format: Some(ImageCompression::Flate),
            ..Default::default()
        };
        let pdf = pdf_with(&image, Some(flate));
        assert_eq!(painted_quarters(&pdf), colors, "encoded, orientation {orientation}");
    }
}

/// `rotation_center_x` and `rotation_center_y` refer to the upright image. The result has to be
/// the same whether the JPEG file is embedded or the image is encoded from its pixels.
#[test]
fn an_image_is_rotated_around_a_point_of_the_upright_picture() {
    let image = RawImage::decode_from_bytes(&with_orientation(&jpeg(), 6), &mut Vec::new()).unwrap();
    let mut pixels_only = image.clone();
    pixels_only.jpeg = None;
    let corners = [image, pixels_only].map(|image| {
        let mut doc = PdfDocument::new("rotation");
        let turned = image.jpeg.is_some();
        let id = doc.add_image(&image);
        let transform = XObjectTransform {
            dpi: Some(72.0),
            rotate: Some(XObjectRotation {
                angle_ccw_degrees: 90.0,
                rotation_center_x: Px(32),
                rotation_center_y: Px(0),
            }),
            ..Default::default()
        };
        let page = PdfPage::new(Mm(210.0), Mm(297.0), vec![Op::UseXobject { id, transform }]);
        let pdf = doc.with_pages(vec![page]).save(&PdfSaveOptions::default(), &mut Vec::new());
        let doc = Document::load_mem(&pdf).unwrap();
        let page = *doc.get_pages().get(&1).unwrap();
        let content = doc.get_and_decode_page_content(page).unwrap();
        let cm = content.operations.iter().find(|op| op.operator == "cm").unwrap();
        let m: Vec<f32> = cm.operands.iter().map(|n| n.as_float().unwrap() as f32).collect();
        // The position of the top left corner of the upright image in the unit square. With
        // orientation 6, that is the bottom left corner of the pixels stored in the JPEG file.
        let (x, y) = if turned { (0.0, 0.0) } else { (0.0, 1.0) };
        [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]]
    });
    for (a, b) in corners[0].iter().zip(corners[1]) {
        assert!((a - b).abs() < 0.01, "{corners:?}");
    }
    // The 32 x 48 image, rotated by 90 degrees counter-clockwise around its bottom right corner.
    assert!((corners[0][0] + 16.0).abs() < 0.01 && (corners[0][1] + 32.0).abs() < 0.01, "{corners:?}");
}

/// The SVG preview has to show the image upright and at the same position as the PDF. This is tested
/// for the original document, whose pixels are upright, and for the document after saving and
/// parsing it, whose pixels are not upright and are rotated by the matrix on the page.
#[test]
fn the_svg_preview_places_the_image_like_the_pdf() {
    let image = RawImage::decode_from_bytes(&with_orientation(&jpeg(), 6), &mut Vec::new()).unwrap();
    let mut doc = PdfDocument::new("preview");
    let id = doc.add_image(&image);
    let transform = XObjectTransform {
        dpi: Some(72.0),
        translate_x: Some(Pt(100.0)),
        translate_y: Some(Pt(200.0)),
        ..Default::default()
    };
    let page = PdfPage::new(Mm(210.0), Mm(297.0), vec![Op::UseXobject { id, transform }]);
    let pdf = doc.with_pages(vec![page]).save(&PdfSaveOptions::default(), &mut Vec::new());
    let parsed = PdfDocument::parse(&pdf, &PdfParseOptions::default(), &mut Vec::new()).unwrap();

    // The matrix of the SVG image, with the y offset converted to PDF coordinates. The last two
    // values are the position of the first pixel on the page.
    let corner = |doc: &PdfDocument| {
        let page = &doc.pages[0];
        let svg = page.to_svg(&doc.resources, &PdfToSvgOptions::default(), &mut Vec::new());
        let tag = &svg[svg.find("<image").expect("an image")..];
        let matrix = &tag[tag.find("matrix(").unwrap() + 7..];
        let m: Vec<f32> = matrix[..matrix.find(')').unwrap()]
            .split(' ')
            .map(|n| n.parse().unwrap())
            .collect();
        let height = page.media_box.height.0;
        m.iter().enumerate().map(|(i, v)| if i == 5 { height - v } else { *v }.round()).collect::<Vec<_>>()
    };
    assert_eq!(corner(&doc), [32.0, 0.0, 0.0, 48.0, 100.0, 248.0]);
    // The stored pixels are rotated: their first row is the right side of the upright image, from
    // top to bottom.
    assert_eq!(corner(&parsed), [0.0, 48.0, -32.0, 0.0, 132.0, 248.0]);
}
