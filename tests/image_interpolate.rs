//! Tests for `RawImage::interpolate`, the `/Interpolate` entry of an image.

use lopdf::{Dictionary, Document, Object};
use printpdf::*;

fn image(data_format: RawImageFormat, channels: usize) -> RawImage {
    RawImage {
        pixels: RawImageData::U8((0..16 * 16 * channels).map(|i| (i * 7) as u8).collect()),
        width: 16,
        height: 16,
        data_format,
        tag: Vec::new(),
        jpeg: None,
        interpolate: false,
    }
}

fn save(image: &RawImage) -> Vec<u8> {
    let mut doc = PdfDocument::new("interpolate");
    let id = doc.add_image(image);
    let ops = vec![Op::UseXobject { id, transform: XObjectTransform::default() }];
    doc.with_pages(vec![PdfPage::new(Mm(210.0), Mm(297.0), ops)])
        .save(&PdfSaveOptions::default(), &mut Vec::new())
}

fn is_image(dict: &Dictionary) -> bool {
    dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Image")
}

/// `/Interpolate` of every image stream in the PDF, soft masks included.
fn interpolate_entries(pdf: &[u8]) -> Vec<bool> {
    let doc = Document::load_mem(pdf).unwrap();
    doc.objects
        .values()
        .filter_map(|o| o.as_stream().ok())
        .filter(|s| is_image(&s.dict))
        .map(|s| s.dict.get(b"Interpolate").unwrap().as_bool().unwrap())
        .collect()
}

#[test]
fn the_image_and_its_soft_mask_are_written_with_the_flag() {
    for (format, channels, streams) in [
        (RawImageFormat::R8, 1, 1),
        (RawImageFormat::RGB8, 3, 1),
        (RawImageFormat::RGBA8, 4, 2),
    ] {
        let mut image = image(format, channels);
        for interpolate in [false, true] {
            image.interpolate = interpolate;
            let entries = interpolate_entries(&save(&image));
            assert_eq!(entries, vec![interpolate; streams], "{format:?}");
        }
    }
}

#[test]
fn json_has_the_field_only_when_it_is_true() {
    let mut image = image(RawImageFormat::R8, 1);
    image.interpolate = true;
    let mut json = serde_json::to_value(&image).unwrap();
    assert_eq!(serde_json::from_value::<RawImage>(json.clone()).unwrap(), image);
    json.as_object_mut().unwrap().remove("interpolate").unwrap();
    image.interpolate = false;
    assert_eq!(serde_json::from_value::<RawImage>(json.clone()).unwrap(), image);
    assert_eq!(serde_json::to_value(&image).unwrap(), json);
}

/// Reading images needs the `images` feature. The PDFs are changed with lopdf, as if another
/// program had written them.
#[cfg(feature = "images")]
mod reading {
    use std::{
        future::Future,
        pin::pin,
        task::{Context, Poll, Waker},
    };

    use super::*;

    /// Sets `/Interpolate` of the images in `pdf` to a reference to the object `true`.
    fn with_indirect_true(pdf: &[u8]) -> Vec<u8> {
        let mut doc = Document::load_mem(pdf).unwrap();
        let id = doc.add_object(true);
        set_interpolate(&mut doc, Object::Reference(id))
    }

    fn with_true(pdf: &[u8]) -> Vec<u8> {
        set_interpolate(&mut Document::load_mem(pdf).unwrap(), Object::Boolean(true))
    }

    fn set_interpolate(doc: &mut Document, value: Object) -> Vec<u8> {
        for object in doc.objects.values_mut() {
            if let Ok(stream) = object.as_stream_mut() {
                if is_image(&stream.dict) {
                    stream.dict.set("Interpolate", value.clone());
                }
            }
        }
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    fn parse(pdf: &[u8]) -> PdfDocument {
        PdfDocument::parse(pdf, &PdfParseOptions::default(), &mut Vec::new()).unwrap()
    }

    fn the_image(doc: &PdfDocument) -> &RawImage {
        let mut images = doc.resources.xobjects.map.values().filter_map(|x| match x {
            XObject::Image(image) => Some(image),
            _ => None,
        });
        let image = images.next().expect("an image");
        assert!(images.next().is_none(), "only one image");
        image
    }

    /// The document that `parse_async` returns. Outside a browser it never waits.
    fn parse_async(pdf: &[u8]) -> PdfDocument {
        let (options, mut warnings) = (PdfParseOptions::default(), Vec::new());
        let parsing = pin!(PdfDocument::parse_async(pdf, &options, &mut warnings));
        match parsing.poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(doc) => doc.unwrap(),
            Poll::Pending => panic!("the parser waits"),
        }
    }

    fn assert_survives_parsing(image: &RawImage, streams: usize) {
        let plain = save(image);
        assert!(!the_image(&parse(&plain)).interpolate);
        for pdf in [with_true(&plain), with_indirect_true(&plain)] {
            for doc in [parse(&pdf), parse_async(&pdf)] {
                assert!(the_image(&doc).interpolate);
                let saved = doc.save(&PdfSaveOptions::default(), &mut Vec::new());
                assert_eq!(interpolate_entries(&saved), vec![true; streams]);
            }
        }
    }

    #[test]
    fn a_bitmap_keeps_the_flag() {
        assert_survives_parsing(&image(RawImageFormat::RGB8, 3), 1);
        assert_survives_parsing(&image(RawImageFormat::RGBA8, 4), 2);
    }

    #[test]
    fn a_16_bit_bitmap_keeps_the_flag() {
        let mut doc = Document::load_mem(&with_true(&save(&image(RawImageFormat::R8, 1)))).unwrap();
        for stream in doc.objects.values_mut().filter_map(|o| o.as_stream_mut().ok()) {
            if is_image(&stream.dict) {
                stream.dict.set("BitsPerComponent", 16);
                stream.dict.remove(b"Filter");
                stream.set_content(vec![7; 16 * 16 * 2]);
            }
        }
        let mut pdf = Vec::new();
        doc.save_to(&mut pdf).unwrap();
        let doc = parse(&pdf);
        assert_eq!(the_image(&doc).data_format, RawImageFormat::R16);
        assert!(the_image(&doc).interpolate);
    }

    /// Some programs write an image file without the `/Filter` that says so.
    #[test]
    #[cfg(feature = "png")]
    fn an_image_file_without_a_filter_keeps_the_flag() {
        let mut plain = image(RawImageFormat::RGB8, 3);
        plain.pixels = RawImageData::U8(vec![128; 16 * 16 * 3]);
        let png = plain.encode_to_bytes(&[OutputImageFormat::Png]).unwrap().0;
        assert!(png.len() < 16 * 16 * 3, "too short to be read as pixels");
        let mut doc = Document::load_mem(&with_true(&save(&plain))).unwrap();
        for stream in doc.objects.values_mut().filter_map(|o| o.as_stream_mut().ok()) {
            if is_image(&stream.dict) {
                stream.dict.remove(b"Filter");
                stream.set_content(png.clone());
            }
        }
        let mut pdf = Vec::new();
        doc.save_to(&mut pdf).unwrap();
        assert!(the_image(&parse(&pdf)).interpolate);
    }

    #[test]
    fn a_malformed_flag_is_false() {
        let plain = save(&image(RawImageFormat::RGB8, 3));
        let mut doc = Document::load_mem(&plain).unwrap();
        let id = doc.new_object_id();
        doc.objects.insert(id, Object::Reference(id));
        let dangling = Object::Reference((id.0 + 1000, 0));
        for value in [Object::Reference(id), dangling, Object::Integer(1), Object::Null] {
            let pdf = set_interpolate(&mut doc.clone(), value);
            assert!(!the_image(&parse(&pdf)).interpolate);
        }
    }

    #[test]
    #[cfg(feature = "jpeg")]
    fn a_jpeg_file_is_embedded_unchanged_with_the_flag() {
        let jpeg = image(RawImageFormat::RGB8, 3)
            .encode_to_bytes(&[OutputImageFormat::Jpeg])
            .unwrap()
            .0;
        let mut decoded = RawImage::decode_from_bytes(&jpeg, &mut Vec::new()).unwrap();
        assert_survives_parsing(&decoded, 1);

        decoded.interpolate = true;
        let pdf = save(&decoded);
        assert_eq!(interpolate_entries(&pdf), [true]);
        let doc = Document::load_mem(&pdf).unwrap();
        assert!(doc
            .objects
            .values()
            .filter_map(|o| o.as_stream().ok())
            .any(|s| s.content == jpeg));
    }

    #[test]
    fn optimize_images_keeps_the_flag() {
        let mut doc = PdfDocument::new("interpolate");
        let mut grey = image(RawImageFormat::R8, 1);
        grey.pixels = RawImageData::U8(vec![128; 16 * 16]);
        let id = doc.add_image(&grey);
        let ops = vec![Op::UseXobject { id, transform: XObjectTransform::default() }];
        let uncompressed = PdfSaveOptions { image_optimization: None, ..Default::default() };
        let pdf = doc
            .with_pages(vec![PdfPage::new(Mm(210.0), Mm(297.0), ops)])
            .save(&uncompressed, &mut Vec::new());
        let pdf = with_true(&pdf);

        let options = ImageOptimizationOptions {
            format: Some(ImageCompression::Flate),
            ..Default::default()
        };
        let mut warnings = Vec::new();
        let optimized = optimize_images(&pdf, &options, &mut warnings).unwrap();
        assert!(warnings.iter().any(|w| w.msg.starts_with("picture ")), "the image is re-encoded");
        assert_eq!(interpolate_entries(&optimized), [true]);
    }
}
