//! Image XObject color spaces, channel order and soft masks for every channel layout.
#![cfg(feature = "images")]

use lopdf::{Document, Object};
use printpdf::*;

fn save_image_with(
    image: &RawImage,
    image_optimization: Option<ImageOptimizationOptions>,
) -> Document {
    let mut doc = PdfDocument::new("channels");
    let id = doc.add_image(image);
    let page = PdfPage::new(
        Mm(50.0),
        Mm(50.0),
        vec![Op::UseXobject {
            id,
            transform: XObjectTransform::default(),
        }],
    );
    doc.with_pages(vec![page]);
    let bytes = doc.save(
        &PdfSaveOptions {
            image_optimization,
            ..Default::default()
        },
        &mut Vec::new(),
    );
    Document::load_mem(&bytes).expect("the PDF loads")
}

fn save_image(image: &RawImage) -> Document {
    save_image_with(image, None)
}

/// The image XObject and its `/SMask` samples, if it has one.
fn image_and_mask(doc: &Document) -> (lopdf::Dictionary, Vec<u8>, Option<Vec<u8>>) {
    let images: Vec<&lopdf::Stream> = doc
        .objects
        .values()
        .filter_map(|object| match object {
            Object::Stream(stream)
                if stream.dict.get(b"Subtype").and_then(Object::as_name).ok()
                    == Some(b"Image") =>
            {
                Some(stream)
            }
            _ => None,
        })
        .collect();
    assert_eq!(images.len(), 2, "colour image and soft mask");
    let (main, mask) = images
        .into_iter()
        .partition::<Vec<_>, _>(|s| s.dict.has(b"SMask"));
    let main = main[0];
    let main_data = if main.dict.has(b"Filter") {
        main.decompressed_content().unwrap()
    } else {
        main.content.clone()
    };
    let mask_data = mask.first().map(|s| {
        if s.dict.has(b"Filter") {
            s.decompressed_content().unwrap()
        } else {
            s.content.clone()
        }
    });
    (main.dict.clone(), main_data, mask_data)
}

#[test]
fn bgra8_is_written_as_rgb_with_a_soft_mask() {
    let image = RawImage {
        pixels: RawImageData::U8(vec![10, 20, 30, 40, 50, 60, 70, 80]),
        width: 2,
        height: 1,
        data_format: RawImageFormat::BGRA8,
        tag: Vec::new(),
        jpeg: None,
        interpolate: false,
    };
    let (dict, color, mask) = image_and_mask(&save_image(&image));
    assert_eq!(
        dict.get(b"ColorSpace").and_then(Object::as_name).ok(),
        Some(&b"DeviceRGB"[..])
    );
    assert_eq!(
        dict.get(b"BitsPerComponent").and_then(Object::as_i64).ok(),
        Some(8)
    );
    assert_eq!(color, vec![30, 20, 10, 70, 60, 50]);
    assert_eq!(mask.as_deref(), Some(&[40, 80][..]));
}

#[test]
fn rgba16_keeps_sixteen_bit_colour_and_splits_alpha() {
    let image = RawImage {
        pixels: RawImageData::U16(vec![0x1234, 0x5678, 0x9abc, 0xddee, 1, 0x0203, 0x0405, 0x1234]),
        width: 2,
        height: 1,
        data_format: RawImageFormat::RGBA16,
        tag: Vec::new(),
        jpeg: None,
        interpolate: false,
    };
    let (dict, color, mask) = image_and_mask(&save_image(&image));
    assert_eq!(
        dict.get(b"ColorSpace").and_then(Object::as_name).ok(),
        Some(&b"DeviceRGB"[..])
    );
    assert_eq!(
        dict.get(b"BitsPerComponent").and_then(Object::as_i64).ok(),
        Some(16)
    );
    assert_eq!(
        color,
        vec![0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05]
    );
    assert_eq!(mask.as_deref(), Some(&[0xdd, 0x12][..]));
}


#[test]
fn lzw_and_run_length_options_still_write_the_soft_mask() {
    let image = RawImage {
        pixels: RawImageData::U8(vec![10, 20, 30, 40, 50, 60, 70, 128]),
        width: 2,
        height: 1,
        data_format: RawImageFormat::RGBA8,
        tag: Vec::new(),
        jpeg: None,
        interpolate: false,
    };
    for format in [ImageCompression::Lzw, ImageCompression::RunLength] {
        let options = ImageOptimizationOptions {
            format: Some(format),
            auto_optimize: Some(false),
            ..Default::default()
        };
        let (_, color, mask) = image_and_mask(&save_image_with(&image, Some(options)));
        assert_eq!(color, vec![10, 20, 30, 50, 60, 70], "{format:?}");
        assert_eq!(mask.as_deref(), Some(&[40, 128][..]), "{format:?}");
    }
}
