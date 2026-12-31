//! Bitmaps and the options for writing them.
//!
//! The types here are available without any feature. Decoding image files and encoding them
//! again needs the `images` feature, plus one feature per file format (`png`, `jpeg`, `gif`,
//! `bmp`, `tiff`, `webp`, ...). Each format feature enables `images`.
//!
//! # How a PDF stores an image
//!
//! A bitmap is an *image XObject* (see [`xobject`](crate::xobject)): a stream of samples and a
//! dictionary that says how to read them (ISO 32000-1, 8.9.5):
//!
//! - `/Width` and `/Height` in pixels,
//! - `/ColorSpace`, here `DeviceGray` or `DeviceRGB`, and `/BitsPerComponent` (1, 8 or 16),
//! - `/Filter`, how the stream bytes are compressed: `FlateDecode` (lossless, zlib) or
//!   `DCTDecode` (JPEG, lossy).
//!
//! The pixels have no alpha channel. Transparency is a second, greyscale image attached as a
//! *soft mask* (`/SMask`, ISO 32000-1, 11.6.5.3).
//!
//! # How this crate models it
//!
//! A [`RawImage`] holds decoded pixels: a [`RawImageData`] buffer, the size and a
//! [`RawImageFormat`] that names the channel layout. Make one with
//! [`RawImage::decode_from_bytes`] or fill the struct yourself. Register it with
//! [`PdfDocument::add_image`](crate::PdfDocument::add_image), place it with
//! [`Op::UseXobject`](crate::Op::UseXobject).
//!
//! JPEG files are embedded without re-encoding them, so they do not lose quality. Only their
//! metadata is removed. If the pixels are modified after decoding, the image is encoded again (see
//! [`RawImage::jpeg`]).
//!
//! The EXIF orientation of photos is applied: the pixels of the [`RawImage`] are upright, and so is
//! the image in the PDF.
//!
//! All other images are encoded when the document is saved: the alpha channel becomes a soft mask
//! and [`PdfSaveOptions::image_optimization`](crate::PdfSaveOptions::image_optimization)
//! ([`ImageOptimizationOptions`]) chooses the filter and whether the image is shrunk. Without
//! the `images` feature, pixels are written as 8-bit samples with `FlateDecode`.
//! `optimize_images` applies the same encoding to a finished PDF.

use std::borrow::Cow;

use serde_derive::{Deserialize, Serialize};

use crate::{ColorBits, ColorSpace};

pub use crate::jpeg::JpegSource;

/// How images are encoded when a document is saved: compression, quality and shrinking.
///
/// By default, an image that was decoded from a JPEG file is not re-encoded: the file is embedded
/// without its metadata (see [`RawImage::jpeg`]). It is re-encoded if
///
/// - `quality` is set,
/// - `format` is a format other than JPEG,
/// - the image is larger than `max_image_size`, or
/// - `convert_to_greyscale` or `dither_greyscale` would change the image.
///
/// All other images are always encoded from their pixels.
///
/// [`PdfSaveOptions::default`](crate::PdfSaveOptions) uses the defaults of this type, which are
/// lossy for color images in other formats, such as PNG: they are encoded as JPEG with quality 0.85
/// (if the `jpeg` feature is enabled). For lossless output, set `format` to
/// [`ImageCompression::Flate`]. With `image_optimization: None`, JPEG files are still embedded
/// without re-encoding, and all other images are written uncompressed.
///
/// A field that is missing in JSON takes its default, and a `None` field is left out of the JSON.
#[derive(Debug, Clone, Serialize, PartialOrd, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageOptimizationOptions {
    /// JPEG quality from 0.0 (smallest) to 1.0 (best). Only used if the image is written as JPEG.
    ///
    /// Default `None`: JPEG files are embedded without re-encoding, other images are encoded with
    /// quality 0.85. If set, JPEG files are re-encoded with this quality, too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<f32>,
    /// Largest uncompressed size of one image, as text: a number and a unit of `b`, `kb`, `mb`
    /// or `gb` (1024 based), such as `"300kb"`. A larger image is scaled down, keeping its aspect
    /// ratio, with nearest-neighbour sampling. Text that does not parse disables the limit.
    /// Default `None` (no limit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_image_size: Option<String>,
    /// Turns greyscale images into pure black and white with Floyd-Steinberg dithering, so they
    /// are written with 1 bit per pixel. For scans of line art. Default `None` (off).
    #[serde(
        default = "default_dither_greyscale",
        skip_serializing_if = "Option::is_none"
    )]
    pub dither_greyscale: Option<bool>,
    /// Converts color images to greyscale. Only has an effect when `auto_optimize` is true.
    /// Default `Some(false)`.
    #[serde(
        default = "default_convert_to_greyscale",
        skip_serializing_if = "Option::is_none"
    )]
    pub convert_to_greyscale: Option<bool>,
    /// Drops the alpha channel of fully opaque images and converts color images whose channels
    /// differ by at most 3 of 255 (about 1%) everywhere to greyscale. JPEG files that can be
    /// embedded without re-encoding are not converted. Default `Some(true)`.
    #[serde(
        default = "default_auto_optimize",
        skip_serializing_if = "Option::is_none"
    )]
    pub auto_optimize: Option<bool>,
    /// Compression to use, default [`ImageCompression::Auto`].
    #[serde(default = "default_format", skip_serializing_if = "Option::is_none")]
    pub format: Option<ImageCompression>,
}

const fn default_convert_to_greyscale() -> Option<bool> {
    Some(false)
}

const fn default_dither_greyscale() -> Option<bool> {
    None
}

const fn default_auto_optimize() -> Option<bool> {
    Some(true)
}

const fn default_format() -> Option<ImageCompression> {
    Some(ImageCompression::Auto)
}

impl Default for ImageOptimizationOptions {
    fn default() -> Self {
        ImageOptimizationOptions {
            quality: None,
            convert_to_greyscale: default_convert_to_greyscale(),
            max_image_size: None,
            dither_greyscale: default_dither_greyscale(),
            auto_optimize: default_auto_optimize(),
            format: default_format(),
        }
    }
}

/// The compression of an image stream. The soft mask (alpha channel) of an image is always
/// written with Flate.
#[derive(Debug, Copy, Clone, Serialize, PartialOrd, PartialEq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageCompression {
    /// Embeds JPEG files without re-encoding. Other color images are encoded as JPEG (lossy, needs
    /// the `jpeg` feature, otherwise Flate), other greyscale images with Flate (lossless).
    #[default]
    Auto,
    /// Embeds JPEG files without re-encoding. Other images are encoded as JPEG (`DCTDecode`, lossy,
    /// needs the `jpeg` feature, otherwise Flate).
    Jpeg,
    /// Written as JPEG (`DCTDecode`), as there is no JPEG 2000 encoder.
    Jpeg2000,
    /// Lossless zlib compression (`FlateDecode`).
    Flate,
    /// Written as Flate (`FlateDecode`), as there is no LZW encoder.
    Lzw,
    /// Written as Flate (`FlateDecode`), as there is no run-length encoder.
    RunLength,
    /// No filter: the samples are stored as they are.
    None,
}

/// An image file format that [`RawImage::encode_to_bytes`] can write.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OutputImageFormat {
    /// PNG, lossless.
    Png,
    /// JPEG, lossy.
    Jpeg,
    /// WebP.
    Webp,
    /// AVIF.
    Avif,
    /// GIF, at most 256 colors.
    Gif,
    /// BMP, uncompressed.
    Bmp,
    /// TIFF.
    Tiff,
    /// TGA.
    Tga,
    /// PNM (portable anymap).
    Pnm,
}

impl OutputImageFormat {
    /// The MIME type of the format, such as `"image/png"`.
    pub fn mime_type(&self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
            Self::Avif => "image/avif",
            Self::Gif => "image/gif",
            Self::Bmp => "image/bmp",
            Self::Tiff => "image/tiff",
            Self::Tga => "image/x-tga",
            Self::Pnm => "image/x-portable-anymap",
        }
    }
}

/// The channel layout and sample type of a [`RawImage`]. Samples of a pixel are stored next to
/// each other, pixels row by row from the top left corner, with no padding between rows.
///
/// The sample type must match [`RawImageData`]: 8-bit formats use `U8`, 16-bit formats `U16`,
/// float formats `F32` (0.0 to 1.0).
#[derive(Debug, Serialize, Deserialize, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(C)]
#[serde(rename_all = "lowercase")]
pub enum RawImageFormat {
    /// One grey channel, 8 bits.
    R8,
    /// Grey and alpha (not red and green), 8 bits each.
    RG8,
    /// Red, green, blue, 8 bits each.
    RGB8,
    /// Red, green, blue, alpha, 8 bits each.
    RGBA8,
    /// One grey channel, 16 bits.
    R16,
    /// Grey and alpha, 16 bits each.
    RG16,
    /// Red, green, blue, 16 bits each.
    RGB16,
    /// Red, green, blue, alpha, 16 bits each.
    RGBA16,
    /// Blue, green, red, 8 bits each.
    BGR8,
    /// Blue, green, red, alpha, 8 bits each.
    BGRA8,
    /// Red, green, blue as 32-bit floats.
    RGBF32,
    /// Red, green, blue, alpha as 32-bit floats.
    RGBAF32,
}

impl RawImageFormat {
    /// The same format without the alpha channel: RGBA becomes RGB, grey and alpha (`RG`)
    /// becomes grey (`R`). Other formats are returned as they are.
    pub fn reduce_to_rgb(&self) -> Self {
        use RawImageFormat::*;
        match self {
            RGBA8 => RGB8,
            RGBA16 => RGB16,
            RGBAF32 => RGBF32,
            BGRA8 => BGR8,
            RG8 => R8,
            RG16 => R16,
            other => *other,
        }
    }

    /// Whether the format has an alpha channel (RGBA, BGRA, and grey with alpha).
    pub fn has_alpha(&self) -> bool {
        use RawImageFormat::*;
        matches!(self, RGBA8 | BGRA8 | RGBA16 | RGBAF32 | RG8 | RG16)
    }

    /// Bits per sample and color space of the format. BGR counts as RGB, and the float formats
    /// are reported as 16 bits.
    pub fn get_color_bits_and_space(&self) -> (ColorBits, ColorSpace) {
        use self::RawImageFormat::*;
        match self {
            R8 => (ColorBits::Bit8, ColorSpace::Greyscale),
            RG8 => (ColorBits::Bit8, ColorSpace::GreyscaleAlpha),
            RGB8 => (ColorBits::Bit8, ColorSpace::Rgb),
            RGBA8 => (ColorBits::Bit8, ColorSpace::Rgba),
            R16 => (ColorBits::Bit16, ColorSpace::Greyscale),
            RG16 => (ColorBits::Bit16, ColorSpace::GreyscaleAlpha),
            RGB16 => (ColorBits::Bit16, ColorSpace::Rgb),
            RGBA16 => (ColorBits::Bit16, ColorSpace::Rgba),
            BGR8 => (ColorBits::Bit8, ColorSpace::Rgb),
            BGRA8 => (ColorBits::Bit8, ColorSpace::Rgba),
            RGBF32 => (ColorBits::Bit16, ColorSpace::Rgb),
            RGBAF32 => (ColorBits::Bit16, ColorSpace::Rgba),
        }
    }

    // Samples per pixel.
    pub(crate) fn channels(&self) -> usize {
        use self::RawImageFormat::*;
        match self {
            R8 | R16 => 1,
            RG8 | RG16 => 2,
            RGB8 | RGB16 | BGR8 | RGBF32 => 3,
            RGBA8 | RGBA16 | BGRA8 | RGBAF32 => 4,
        }
    }
}

/// The samples of a [`RawImage`], in the order [`RawImageFormat`] describes.
///
/// Serialized as `{"u8b64": "<base64>"}`, `{"u16b64": ...}` or `{"f32b64": ...}`, with 16-bit and
/// float samples packed little-endian. The array forms `{"u8": [1, 2, 3]}`, `{"u16": [...]}` and
/// `{"f32": [...]}` are accepted when reading.
#[derive(Debug, Clone, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "RawImageDataWire", into = "RawImageDataWire")]
pub enum RawImageData {
    /// 8-bit samples.
    U8(Vec<u8>),
    /// 16-bit samples.
    U16(Vec<u16>),
    /// 32-bit float samples.
    F32(Vec<f32>),
}

/// Wire format for [`RawImageData`]. Base64 is smaller and much faster to parse than a JSON
/// array of numbers.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum RawImageDataWire {
    U8(Vec<u8>),
    U16(Vec<u16>),
    F32(Vec<f32>),
    U8B64(String),
    U16B64(String),
    F32B64(String),
}

impl From<RawImageData> for RawImageDataWire {
    fn from(d: RawImageData) -> Self {
        use base64::Engine;
        let b64 = |bytes: &[u8]| base64::prelude::BASE64_STANDARD.encode(bytes);
        match d {
            RawImageData::U8(v) => RawImageDataWire::U8B64(b64(&v)),
            RawImageData::U16(v) => {
                let bytes: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
                RawImageDataWire::U16B64(b64(&bytes))
            }
            RawImageData::F32(v) => {
                let bytes: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
                RawImageDataWire::F32B64(b64(&bytes))
            }
        }
    }
}

impl TryFrom<RawImageDataWire> for RawImageData {
    type Error = String;
    fn try_from(w: RawImageDataWire) -> Result<Self, String> {
        use base64::Engine;
        let dec = |s: &str| {
            base64::prelude::BASE64_STANDARD
                .decode(s)
                .map_err(|e| format!("pixel data base64: {e}"))
        };
        Ok(match w {
            RawImageDataWire::U8(v) => RawImageData::U8(v),
            RawImageDataWire::U16(v) => RawImageData::U16(v),
            RawImageDataWire::F32(v) => RawImageData::F32(v),
            RawImageDataWire::U8B64(s) => RawImageData::U8(dec(&s)?),
            RawImageDataWire::U16B64(s) => {
                let b = dec(&s)?;
                if b.len() % 2 != 0 {
                    return Err("u16b64 pixel data has odd byte length".to_string());
                }
                RawImageData::U16(
                    b.as_chunks::<2>().0.iter()
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .collect(),
                )
            }
            RawImageDataWire::F32B64(s) => {
                let b = dec(&s)?;
                if b.len() % 4 != 0 {
                    return Err("f32b64 pixel data length not a multiple of 4".to_string());
                }
                RawImageData::F32(
                    b.as_chunks::<4>().0.iter()
                        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                        .collect(),
                )
            }
        })
    }
}

#[cfg(test)]
mod pixel_wire_tests {
    use super::*;

    #[test]
    fn pixels_serialize_as_base64_and_accept_legacy_arrays() {
        let d = RawImageData::U8(vec![1, 2, 3, 255]);
        let json = serde_json::to_string(&d).unwrap();
        assert!(json.contains("u8b64"), "new format must be base64: {json}");
        assert_eq!(serde_json::from_str::<RawImageData>(&json).unwrap(), d);
        // the array form is accepted when reading
        let legacy: RawImageData = serde_json::from_str(r#"{"u8":[1,2,3,255]}"#).unwrap();
        assert_eq!(legacy, d);

        let d16 = RawImageData::U16(vec![0x0102, 0xFFEE]);
        let json16 = serde_json::to_string(&d16).unwrap();
        assert_eq!(serde_json::from_str::<RawImageData>(&json16).unwrap(), d16);
    }
}

/// A decoded bitmap: pixels, size and channel layout. Available without the `images` feature.
///
/// `pixels` must hold `width * height * channels` samples, or encoding the image fails or
/// produces garbage.
///
/// # Examples
///
/// Build an image, register it with the document and paint it on a page. Reading an image file
/// instead needs the `images` feature and the feature of its format: see
/// [`RawImage::decode_from_bytes`].
///
/// ```
/// use printpdf::*;
///
/// // 2 x 2 pixels, RGB: red, green / blue, yellow.
/// let image = RawImage {
///     pixels: RawImageData::U8(vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0]),
///     width: 2,
///     height: 2,
///     data_format: RawImageFormat::RGB8,
///     tag: Vec::new(),
///     jpeg: None,
///     interpolate: false,
/// };
/// let mut doc = PdfDocument::new("Image");
/// let id = doc.add_image(&image);
/// let ops = vec![Op::UseXobject {
///     id,
///     transform: XObjectTransform {
///         dpi: Some(1.44), // 2 px at 1.44 dpi are 100 pt
///         translate_x: Some(Pt(50.0)),
///         translate_y: Some(Pt(600.0)),
///         ..Default::default()
///     },
/// }];
/// let page = PdfPage::new(Mm(210.0), Mm(297.0), ops);
/// let bytes = doc.with_pages(vec![page]).save(&PdfSaveOptions::default(), &mut Vec::new());
/// assert!(bytes.starts_with(b"%PDF"));
/// ```
#[derive(Debug, Clone, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct RawImage {
    /// The samples, row by row from the top left corner.
    pub pixels: RawImageData,
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// The channel layout of `pixels`.
    pub data_format: RawImageFormat,
    /// Free bytes for the caller to label the image. Not written to the PDF.
    pub tag: Vec<u8>,
    /// The JPEG file that this image was decoded from. It is embedded in the PDF instead of
    /// encoding `pixels` again, which would reduce the quality.
    ///
    /// Set by [`RawImage::decode_from_bytes`] for JPEG files. Use `None` if you create a
    /// [`RawImage`] yourself.
    ///
    /// You can modify the other fields without resetting this one: if the image no longer matches
    /// the file, the file is ignored and the image is encoded from `pixels`. Set this field to
    /// `None` to always encode the image from `pixels`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jpeg: Option<JpegSource>,
    /// Asks the PDF viewer to smooth the image when it is drawn larger than its pixels
    /// (`/Interpolate`). Useful for photos and scans with a low resolution. Leave it `false` for
    /// barcodes and pixel art, which need sharp edges. It also applies to the alpha channel.
    ///
    /// This is only a hint: a viewer may ignore it, or smooth images without it. PDF/A does not
    /// allow it, so it is turned off in PDF/A files, with a warning.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub interpolate: bool,
}

/// Whether decoding applies the EXIF orientation of a photo.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum ExifOrientation {
    /// Rotate or mirror the pixels so that the image is upright, as image viewers do.
    Apply,
    /// Return the pixels in the order in which they are stored in the file. Used for images inside
    /// a PDF, because PDF viewers ignore EXIF data.
    AsStored,
}

impl RawImage {
    /// Decodes an image file (the format is detected from the bytes) into pixels.
    ///
    /// The result is 8-bit, 16-bit or float, with or without alpha, as the file has it.
    /// If the file has an EXIF orientation, it is applied: `pixels`, `width` and `height` are those
    /// of the upright image.
    ///
    /// For a JPEG file, the file itself is also kept in [`RawImage::jpeg`], without its metadata,
    /// so that it can be embedded in the PDF without re-encoding it.
    ///
    /// `warnings` receives info messages (page 0, operation 0) about the detected format and
    /// size, and a warning when the decoder fails.
    ///
    /// Requires the `images` feature and the feature of the file format (`png`, `jpeg`, `gif`,
    /// `bmp`, `tiff`, `webp`, ...).
    ///
    /// # Errors
    ///
    /// Returns a message when the format is not recognized or its feature is not enabled, when
    /// decoding fails, when the picture needs more than 512 MiB decoded or has a side longer
    /// than 1,048,576 pixels, or for a color type that has no [`RawImageFormat`].
    ///
    /// # Examples
    ///
    /// ```
    /// # #[cfg(feature = "png")] {
    /// use printpdf::*;
    ///
    /// let image = RawImage {
    ///     pixels: RawImageData::U8(vec![255, 0, 0, 0, 255, 0]),
    ///     width: 2,
    ///     height: 1,
    ///     data_format: RawImageFormat::RGB8,
    ///     tag: Vec::new(),
    ///     jpeg: None,
    ///     interpolate: false,
    /// };
    /// // Normally these bytes come from a file: std::fs::read("picture.png")
    /// let (png, _) = image.encode_to_bytes(&[OutputImageFormat::Png]).unwrap();
    /// let decoded = RawImage::decode_from_bytes(&png, &mut Vec::new()).unwrap();
    /// assert_eq!((decoded.width, decoded.height), (2, 1));
    /// # }
    /// ```
    pub fn decode_from_bytes(
        bytes: &[u8],
        warnings: &mut Vec<crate::PdfWarnMsg>,
    ) -> Result<Self, String> {
        Self::decode(bytes, warnings, ExifOrientation::Apply)
    }

    /// Like [`RawImage::decode_from_bytes`]. In a browser (`wasm32` with the `js-sys` feature) it
    /// tries the browser's own decoder first, which reads more formats, and falls back to
    /// [`RawImage::decode_from_bytes`].
    pub async fn decode_from_bytes_async(
        bytes: &[u8],
        warnings: &mut Vec<crate::PdfWarnMsg>,
    ) -> Result<Self, String> {
        Self::decode_async(bytes, warnings, ExifOrientation::Apply).await
    }

    #[cfg(not(feature = "images"))]
    pub(crate) fn decode(
        _bytes: &[u8],
        _warnings: &mut Vec<crate::PdfWarnMsg>,
        _exif: ExifOrientation,
    ) -> Result<Self, String> {
        Err("decoding an image file requires the 'images' feature".to_string())
    }

    #[cfg(not(feature = "images"))]
    pub(crate) async fn decode_async(
        bytes: &[u8],
        warnings: &mut Vec<crate::PdfWarnMsg>,
        exif: ExifOrientation,
    ) -> Result<Self, String> {
        Self::decode(bytes, warnings, exif)
    }

    /// Without the `images` feature: returns a 1 x 1 transparent PNG whatever the image is.
    #[cfg(not(feature = "images"))]
    pub fn encode_to_bytes(&self, formats: &[OutputImageFormat]) -> Result<(Vec<u8>, OutputImageFormat), String> {
        let png_data = vec![
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, // PNG signature
            0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, // IHDR chunk
            0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, // 1x1 dimensions
            0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89,
            0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, // IDAT chunk
            0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01,
            0x0D, 0x0A, 0x2D, 0xB4,
            0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, // IEND chunk
            0xAE, 0x42, 0x60, 0x82,
        ];
        let format = formats.first().copied().unwrap_or(OutputImageFormat::Png);
        Ok((png_data, format))
    }

    /// Without the `images` feature: same as [`RawImage::encode_to_bytes`].
    #[cfg(not(feature = "images"))]
    pub async fn encode_to_bytes_async(&self, formats: &[OutputImageFormat]) -> Result<(Vec<u8>, OutputImageFormat), String> {
        self.encode_to_bytes(formats)
    }
}

/// The sample width of a split image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum SampleDepth {
    /// Always 8-bit samples, as the no-codec fallback writes them.
    Eight,
    /// Keep 16-bit samples for 16-bit and float formats; 8-bit formats stay 8-bit.
    Native,
}

/// A `RawImage` with alpha split off and colours in RGB order.
pub(crate) struct SplitRawImage<'a> {
    /// The colour samples without alpha, in `color_format`'s layout. Borrowed when the input is
    /// already in the output layout (`R8`/`RGB8` as 8-bit samples).
    pub color: Cow<'a, [u8]>,
    /// The colour format without alpha: `R8`/`RGB8` or `R16`/`RGB16`.
    pub color_format: RawImageFormat,
    /// One 8-bit alpha sample per pixel, or `None` when the format has no alpha channel.
    pub alpha: Option<Vec<u8>>,
}

fn sample_u8(data: &RawImageData, index: usize) -> u8 {
    match data {
        RawImageData::U8(values) => values.get(index).copied().unwrap_or(0),
        RawImageData::U16(values) => values.get(index).map_or(0, |v| (v >> 8) as u8),
        RawImageData::F32(values) => values.get(index).map_or(0, |v| {
            let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
            (v * 255.0).round() as u8
        }),
    }
}

fn sample_u16(data: &RawImageData, index: usize) -> u16 {
    match data {
        RawImageData::U8(values) => values
            .get(index)
            .map_or(0, |v| u16::from(*v) * 257),
        RawImageData::U16(values) => values.get(index).copied().unwrap_or(0),
        RawImageData::F32(values) => values.get(index).map_or(0, |v| {
            let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
            (v * 65535.0).round() as u16
        }),
    }
}

/// Splits the alpha channel off `im` and puts BGR/BGRA pixels into RGB order. Handles every
/// channel layout and sample type, including mismatched buffer lengths without panicking.
pub(crate) fn split_raw_image<'a>(im: &'a RawImage, depth: SampleDepth) -> SplitRawImage<'a> {
    let format = im.data_format;
    // `R8` and `RGB8` with 8-bit samples are already in output layout at both depths.
    if matches!(format, RawImageFormat::R8 | RawImageFormat::RGB8) {
        if let RawImageData::U8(data) = &im.pixels {
            return SplitRawImage {
                color: Cow::Borrowed(data.as_slice()),
                color_format: format,
                alpha: None,
            };
        }
    }
    let channels = format.channels();
    let has_alpha = format.has_alpha();
    let base_channels = if channels >= 3 { 3 } else { 1 };
    let bgr = matches!(format, RawImageFormat::BGR8 | RawImageFormat::BGRA8);
    let wide = depth == SampleDepth::Native
        && matches!(
            format.get_color_bits_and_space().0,
            ColorBits::Bit16
        );
    let sample_count = match &im.pixels {
        RawImageData::U8(v) => v.len(),
        RawImageData::U16(v) => v.len(),
        RawImageData::F32(v) => v.len(),
    };
    let pixel_count = sample_count / channels.max(1);
    let bytes_per_pixel = base_channels * if wide { 2 } else { 1 };
    let mut color = Vec::with_capacity(pixel_count.saturating_mul(bytes_per_pixel));
    let mut alpha = has_alpha.then(|| Vec::with_capacity(pixel_count));
    let color_offsets: &[usize] = if base_channels == 1 {
        &[0]
    } else if bgr {
        &[2, 1, 0]
    } else {
        &[0, 1, 2]
    };
    for pixel in 0..pixel_count {
        let base = pixel * channels;
        for &offset in color_offsets {
            let index = base + offset;
            if wide {
                color.extend_from_slice(&sample_u16(&im.pixels, index).to_be_bytes());
            } else {
                color.push(sample_u8(&im.pixels, index));
            }
        }
        if let Some(alpha) = alpha.as_mut() {
            alpha.push(sample_u8(&im.pixels, base + channels - 1));
        }
    }
    let color_format = match (base_channels, wide) {
        (1, false) => RawImageFormat::R8,
        (3, false) => RawImageFormat::RGB8,
        (1, true) => RawImageFormat::R16,
        _ => RawImageFormat::RGB16,
    };
    SplitRawImage {
        color: Cow::Owned(color),
        color_format,
        alpha,
    }
}

/// The dictionary of an image XObject (ISO 32000-1, 8.9.5), without a `/Filter`.
pub(crate) fn image_xobject_dict(
    width: usize,
    height: usize,
    bits_per_component: i64,
    color_space: &str,
    interpolate: bool,
) -> lopdf::Dictionary {
    use lopdf::Object::{Boolean, Integer, Name};
    lopdf::Dictionary::from_iter(vec![
        ("Type", Name("XObject".into())),
        ("Subtype", Name("Image".into())),
        ("Width", Integer(width as i64)),
        ("Height", Integer(height as i64)),
        ("BitsPerComponent", Integer(bits_per_component)),
        ("ColorSpace", Name(color_space.into())),
        ("Interpolate", Boolean(interpolate)),
    ])
}

/// Encodes a `RawImage` as an image XObject stream without an image codec: 8-bit samples with
/// `FlateDecode`, so documents with images can be saved when the `images` feature is off.
/// Alpha becomes a greyscale `/SMask`. 16-bit and float samples are reduced to 8 bits.
#[cfg(not(feature = "images"))]
pub(crate) fn raw_image_to_basic_stream(
    im: &RawImage,
    doc: &mut lopdf::Document,
) -> lopdf::Stream {
    use lopdf::Object::{Name, Reference};

    fn flate(data: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut e =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        let _ = e.write_all(data);
        e.finish().unwrap_or_default()
    }

    let split = split_raw_image(im, SampleDepth::Eight);
    let (_, space) = split.color_format.get_color_bits_and_space();
    let mut dict = image_xobject_dict(
        im.width,
        im.height,
        8,
        space.as_string(),
        im.interpolate,
    );
    dict.set("Filter", Name("FlateDecode".into()));
    if let Some(alpha) = &split.alpha {
        let mut smask_dict = image_xobject_dict(
            im.width,
            im.height,
            8,
            "DeviceGray",
            im.interpolate,
        );
        smask_dict.set("Filter", Name("FlateDecode".into()));
        let smask_id = doc.add_object(lopdf::Stream::new(smask_dict, flate(alpha)));
        dict.set("SMask", Reference(smask_id));
    }
    lopdf::Stream::new(dict, flate(&split.color)).with_compression(false)
}
