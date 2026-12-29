//! Tests for embedding JPEG files in a PDF without re-encoding them, and for the cases in which they
//! have to be re-encoded: the image was modified, or the options require it.

#![cfg(all(feature = "images", feature = "jpeg"))]

use lopdf::{Document, Object, Stream};
use printpdf::*;

const PHOTO: &[u8] = include_bytes!("../examples/assets/img/cat.jpg");

fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0xff, marker];
    out.extend((payload.len() as u16 + 2).to_be_bytes());
    out.extend(payload);
    out
}

/// Inserts `segments` right after the start marker of a JPEG file.
fn with_segments(jpeg: &[u8], segments: &[u8]) -> Vec<u8> {
    [&jpeg[..2], segments, &jpeg[2..]].concat()
}

/// A small JPEG file with a color gradient.
fn color_jpeg() -> Vec<u8> {
    let pixels = (0..40 * 24).flat_map(|i| [(i % 40 * 6) as u8, (i / 40 * 10) as u8, 90]).collect();
    encode(pixels, RawImageFormat::RGB8)
}

fn grey_jpeg() -> Vec<u8> {
    encode((0..40 * 24).map(|i| (i % 40 * 6) as u8).collect(), RawImageFormat::R8)
}

fn encode(pixels: Vec<u8>, data_format: RawImageFormat) -> Vec<u8> {
    let image = RawImage {
        pixels: RawImageData::U8(pixels),
        width: 40,
        height: 24,
        data_format,
        tag: Vec::new(),
        jpeg: None,
        interpolate: false,
    };
    image.encode_to_bytes(&[OutputImageFormat::Jpeg]).unwrap().0
}

fn decode(file: &[u8]) -> RawImage {
    RawImage::decode_from_bytes(file, &mut Vec::new()).unwrap()
}

fn save(image: &RawImage, image_optimization: Option<ImageOptimizationOptions>) -> Vec<u8> {
    let mut doc = PdfDocument::new("jpeg");
    let id = doc.add_image(image);
    let ops = vec![Op::UseXobject { id, transform: XObjectTransform::default() }];
    doc.with_pages(vec![PdfPage::new(Mm(210.0), Mm(297.0), ops)]).save(
        &PdfSaveOptions { image_optimization, ..Default::default() },
        &mut Vec::new(),
    )
}

/// Returns the image stream of a PDF that contains exactly one image.
fn image_stream(pdf: &[u8]) -> Stream {
    let doc = Document::load_mem(pdf).unwrap();
    let images: Vec<&Stream> = doc
        .objects
        .values()
        .filter_map(|o| o.as_stream().ok())
        .filter(|s| s.dict.get(b"Subtype").and_then(Object::as_name).ok() == Some(b"Image"))
        .collect();
    assert_eq!(images.len(), 1);
    images[0].clone()
}

fn name(stream: &Stream, key: &[u8]) -> String {
    let name = stream.dict.get(key).and_then(Object::as_name).unwrap_or(b"");
    String::from_utf8(name.to_vec()).unwrap()
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// The part of a JPEG file that starts at its first quantization table. It contains everything that
/// is needed to decode the image. The metadata comes before it.
fn picture_data(jpeg: &[u8]) -> &[u8] {
    let start = jpeg.windows(2).position(|w| w == [0xff, 0xdb]).unwrap();
    &jpeg[start..]
}

fn defaults() -> Option<ImageOptimizationOptions> {
    Some(ImageOptimizationOptions::default())
}

#[test]
fn a_photo_is_written_with_its_own_compressed_data() {
    // Make sure that the test photo has metadata that has to be removed.
    assert!(contains(PHOTO, b"Exif") && contains(PHOTO, b"Canon"));
    for options in [defaults(), None] {
        let pdf = save(&decode(PHOTO), options);
        let stream = image_stream(&pdf);
        assert_eq!(name(&stream, b"Filter"), "DCTDecode");
        assert_eq!(name(&stream, b"ColorSpace"), "DeviceRGB");
        assert_eq!(stream.dict.get(b"Width").unwrap().as_i64().unwrap(), 1920);
        assert_eq!(stream.dict.get(b"Height").unwrap().as_i64().unwrap(), 1080);
        assert!(stream.content.ends_with(picture_data(PHOTO)));
        assert!(!contains(&pdf, b"Exif") && !contains(&pdf, b"Canon"));
    }
}

#[test]
fn a_grey_jpeg_is_written_as_device_gray() {
    let jpeg = grey_jpeg();
    let stream = image_stream(&save(&decode(&jpeg), defaults()));
    assert_eq!(name(&stream, b"ColorSpace"), "DeviceGray");
    assert_eq!(stream.content, jpeg);
}

#[test]
fn private_data_does_not_get_into_the_pdf() {
    let jpeg = color_jpeg();
    let private = [
        segment(0xe1, b"Exif\0\0MM\0\x2a\0\0\0\x08\0\0 GPSLatitude 47.99"),
        segment(0xe1, b"http://ns.adobe.com/xap/1.0/\0<xmp>GPSLongitude</xmp>"),
        segment(0xed, b"Photoshop 3.0\0 a byline"),
        segment(0xfe, b"a comment"),
    ]
    .concat();
    let mut file = with_segments(&jpeg, &private);
    file.extend(b"a trailer");
    let options = PdfSaveOptions { optimize: false, ..Default::default() };
    let mut doc = PdfDocument::new("private");
    doc.add_image(&decode(&file));
    let pdf = doc.save(&options, &mut Vec::new());
    for needle in ["Exif", "GPS", "xmp>", "byline", "a comment", "a trailer"] {
        assert!(contains(&file, needle.as_bytes()));
        assert!(!contains(&pdf, needle.as_bytes()), "{needle}");
    }
    assert_eq!(image_stream(&pdf).content, jpeg);
}

/// Covers modifications of the public fields as well as the methods that modify the pixels.
#[test]
fn a_changed_image_is_written_from_its_pixels() {
    let jpeg = color_jpeg();
    type Change = fn(&mut RawImage);
    let changes: [(&str, Change); 9] = [
        ("one sample", |image| match &mut image.pixels {
            RawImageData::U8(pixels) => pixels[1000] ^= 1,
            _ => panic!("not an 8-bit image"),
        }),
        ("two pixels swapped", |image| match &mut image.pixels {
            RawImageData::U8(pixels) => pixels.swap(0, 60),
            _ => panic!("not an 8-bit image"),
        }),
        ("other pixels", |image| image.pixels = RawImageData::U8(vec![9; 40 * 24 * 3])),
        ("the layout", |image| image.data_format = RawImageFormat::BGR8),
        ("the shape", |image| (image.width, image.height) = (24, 40)),
        ("cropped", |image| {
            image.height = 10;
            if let RawImageData::U8(pixels) = &mut image.pixels {
                pixels.truncate(40 * 10 * 3);
            }
        }),
        ("greyscale", |image| image.convert_to_greyscale().unwrap()),
        ("scaled", |image| image.resize_to_fit_size(500).unwrap()),
        ("the file of another image", |image| image.jpeg = decode(&grey_jpeg()).jpeg),
    ];
    let untouched = decode(&jpeg);
    assert_eq!(image_stream(&save(&untouched, None)).content, jpeg);
    for (what, change) in changes {
        let mut image = untouched.clone();
        change(&mut image);
        let mut pixels_only = image.clone();
        pixels_only.jpeg = None;
        for options in [None, defaults()] {
            let written = image_stream(&save(&image, options.clone()));
            let expected = image_stream(&save(&pixels_only, options));
            assert_ne!(written.content, jpeg, "{what}");
            assert_eq!(written.content, expected.content, "{what}");
            assert_eq!(written.dict, expected.dict, "{what}");
        }
    }
}

#[test]
fn a_tag_does_not_change_the_image() {
    let jpeg = color_jpeg();
    let mut image = decode(&jpeg);
    image.tag = vec![1, 2, 3];
    assert_eq!(image_stream(&save(&image, defaults())).content, jpeg);
}

#[test]
fn options_that_need_new_pixels_encode_again() {
    let (color, grey) = (color_jpeg(), grey_jpeg());
    let with = |change: fn(&mut ImageOptimizationOptions)| {
        let mut options = ImageOptimizationOptions::default();
        change(&mut options);
        options
    };
    let is_original = |jpeg: &[u8], options: &ImageOptimizationOptions| {
        image_stream(&save(&decode(jpeg), Some(options.clone()))).content == jpeg
    };

    for (what, options) in [
        ("quality", with(|o| o.quality = Some(0.85))),
        ("flate", with(|o| o.format = Some(ImageCompression::Flate))),
        ("lzw", with(|o| o.format = Some(ImageCompression::Lzw))),
        ("run length", with(|o| o.format = Some(ImageCompression::RunLength))),
        ("no filter", with(|o| o.format = Some(ImageCompression::None))),
        // The images have 40 x 24 pixels: 2880 bytes in color, 960 bytes in greyscale.
        ("size", with(|o| o.max_image_size = Some("959b".to_string()))),
    ] {
        assert!(!is_original(&color, &options), "{what}, color");
        assert!(!is_original(&grey, &options), "{what}, grey");
    }
    let to_grey = with(|o| o.convert_to_greyscale = Some(true));
    let dither = with(|o| o.dither_greyscale = Some(true));
    assert!(!is_original(&color, &to_grey));
    assert!(!is_original(&grey, &dither));

    // Options that would not change the image do not cause re-encoding.
    assert!(is_original(&grey, &to_grey));
    assert!(is_original(&color, &dither));
    for options in [
        with(|o| o.format = Some(ImageCompression::Jpeg)),
        with(|o| o.format = Some(ImageCompression::Auto)),
        with(|o| o.format = None),
        with(|o| o.max_image_size = Some("2880b".to_string())),
        with(|o| o.max_image_size = Some("no size".to_string())),
        with(|o| o.auto_optimize = Some(false)),
        with(|o| o.auto_optimize = None),
    ] {
        assert!(is_original(&color, &options), "{options:?}");
        assert!(is_original(&grey, &options), "{options:?}");
    }
    // A color image that only contains shades of grey. `auto_optimize` alone does not re-encode it.
    // With `dither_greyscale` it is re-encoded, because `auto_optimize` makes it a greyscale image.
    let nearly_grey = encode(
        (0..40 * 24).flat_map(|i| [(i % 40 * 6) as u8; 3]).collect(),
        RawImageFormat::RGB8,
    );
    assert!(is_original(&nearly_grey, &ImageOptimizationOptions::default()));
    assert!(!is_original(&nearly_grey, &dither));
}

#[test]
fn a_damaged_or_unusual_jpeg_is_encoded_again_or_refused() {
    let jpeg = color_jpeg();
    // Decoders accept a file without an end marker, but it must not be embedded in a PDF.
    let cut = &jpeg[..jpeg.len() - 2];
    if let Ok(image) = RawImage::decode_from_bytes(cut, &mut Vec::new()) {
        assert!(image.jpeg.is_none());
        let stream = image_stream(&save(&image, defaults()));
        assert_ne!(stream.content, cut);
        assert_eq!(name(&stream, b"Filter"), "DCTDecode");
    }
    // Truncating the file or damaging a byte at any position must not cause a panic.
    for i in 0..jpeg.len() {
        let mut damaged = jpeg.clone();
        damaged[i] ^= 0x55;
        for file in [&jpeg[..i], &damaged] {
            if let Ok(image) = RawImage::decode_from_bytes(file, &mut Vec::new()) {
                save(&image, defaults());
            }
        }
    }
}

#[test]
fn a_jpeg_survives_reading_and_saving_the_pdf() {
    let jpeg = color_jpeg();
    let mut pdf = save(&decode(&jpeg), defaults());
    for _ in 0..2 {
        let doc = PdfDocument::parse(&pdf, &PdfParseOptions::default(), &mut Vec::new()).unwrap();
        pdf = doc.save(&PdfSaveOptions::default(), &mut Vec::new());
        assert_eq!(image_stream(&pdf).content, jpeg);
    }
}

#[test]
fn a_jpeg_survives_json() {
    use base64::Engine;
    let jpeg = color_jpeg();
    let image = decode(&jpeg);
    let json = serde_json::to_string(&image).unwrap();
    let back: RawImage = serde_json::from_str(&json).unwrap();
    assert_eq!(back, image);
    assert_eq!(image_stream(&save(&back, defaults())).content, jpeg);

    // JSON from versions without the `jpeg` field can still be read.
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value.as_object_mut().unwrap().remove("jpeg");
    let old: RawImage = serde_json::from_value(value.clone()).unwrap();
    assert!(old.jpeg.is_none());
    assert!(!serde_json::to_string(&old).unwrap().contains("jpeg"));

    // A JPEG file from JSON is validated, and its metadata is removed.
    let private = with_segments(&jpeg, &segment(0xfe, b"a comment"));
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["jpeg"]["data"] = base64::prelude::BASE64_STANDARD.encode(private).into();
    let cleaned: RawImage = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(image_stream(&save(&cleaned, defaults())).content, jpeg);
    value["jpeg"]["data"] = "AAAA".into();
    assert!(serde_json::from_value::<RawImage>(value).is_err());
}

#[test]
fn a_jpeg_in_a_form_is_written_as_it_is() {
    let jpeg = color_jpeg();
    let mut resources = PdfResources::default();
    let id = XObjectId("Photo".to_string());
    resources.xobjects.map.insert(id.clone(), XObject::Image(decode(&jpeg)));
    let ops = vec![Op::UseXobject { id, transform: XObjectTransform::default() }];
    let form = FormXObject::new(Rect::from_wh(Pt(100.0), Pt(100.0)), ops).with_resources(resources);
    let mut doc = PdfDocument::new("form");
    let id = doc.add_form(&form);
    let ops = vec![Op::UseXobject { id, transform: XObjectTransform::default() }];
    let pdf = doc
        .with_pages(vec![PdfPage::new(Mm(210.0), Mm(297.0), ops)])
        .save(&PdfSaveOptions::default(), &mut Vec::new());
    assert_eq!(image_stream(&pdf).content, jpeg);
}

/// Images from HTML (`<img>`) are embedded without re-encoding, too.
#[cfg(feature = "html")]
#[test]
fn an_html_image_is_written_as_it_is() {
    let images = [("cat.jpg".to_string(), Base64OrRaw::Raw(PHOTO.to_vec()))].into();
    let html = r#"<html><body><img src="cat.jpg" style="width: 300px; height: 169px;" /></body></html>"#;
    let doc = PdfDocument::from_html(
        html,
        &images,
        &Default::default(),
        &GeneratePdfOptions::default(),
        &mut Vec::new(),
    )
    .unwrap();
    let stream = image_stream(&doc.save(&PdfSaveOptions::default(), &mut Vec::new()));
    assert!(stream.content.ends_with(picture_data(PHOTO)));
}
