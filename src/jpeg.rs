//! Embeds JPEG files in a PDF without re-encoding them.
//!
//! PDF viewers can decode JPEG data themselves (`/Filter /DCTDecode`, ISO 32000-1, 7.4.8), so the
//! compressed data of a JPEG file can be copied into the PDF without any loss of quality.
//!
//! - [`JpegFile`] parses the segments of a JPEG file, without decoding the image. It strips the
//!   metadata and rejects files that PDF viewers might display with different colors.
//! - [`JpegSource`] links a [`JpegFile`] to the decoded pixels of a [`RawImage`], to detect whether
//!   the pixels were modified after decoding.

use std::hash::Hasher;

use serde_derive::{Deserialize, Serialize};

use crate::image_types::{RawImage, RawImageData};

/// The EXIF orientation of a photo.
///
/// Cameras store the pixels in the order in which the sensor reads them, even when the camera is
/// held sideways. The EXIF orientation tells how to rotate or mirror the stored pixels to get the
/// upright image. The variants name that operation.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(crate) enum ImageOrientation {
    /// EXIF value 1: the stored pixels are already upright.
    #[default]
    Upright,
    /// EXIF value 2: swap left and right.
    FlipHorizontal,
    /// EXIF value 3: rotate by 180 degrees.
    Rotate180,
    /// EXIF value 4: swap top and bottom.
    FlipVertical,
    /// EXIF value 5: mirror across the diagonal from the top left to the bottom right corner.
    Transpose,
    /// EXIF value 6: rotate by 90 degrees clockwise.
    Rotate90,
    /// EXIF value 7: mirror across the diagonal from the top right to the bottom left corner.
    Transverse,
    /// EXIF value 8: rotate by 90 degrees counter-clockwise (270 degrees clockwise).
    Rotate270,
}

impl ImageOrientation {
    /// Converts the value of the EXIF orientation tag. Returns `None` if it is not in 1 to 8.
    pub(crate) fn from_exif(number: u8) -> Option<Self> {
        Some(match number {
            1 => Self::Upright,
            2 => Self::FlipHorizontal,
            3 => Self::Rotate180,
            4 => Self::FlipVertical,
            5 => Self::Transpose,
            6 => Self::Rotate90,
            7 => Self::Transverse,
            8 => Self::Rotate270,
            _ => return None,
        })
    }

    fn to_exif(self) -> u8 {
        match self {
            Self::Upright => 1,
            Self::FlipHorizontal => 2,
            Self::Rotate180 => 3,
            Self::FlipVertical => 4,
            Self::Transpose => 5,
            Self::Rotate90 => 6,
            Self::Transverse => 7,
            Self::Rotate270 => 8,
        }
    }

    /// The PDF transformation matrix that makes the image upright.
    ///
    /// PDF draws every image into the unit square (0, 0) to (1, 1). This matrix rotates or mirrors
    /// the image within that square, so it has to be applied before the matrix that scales the
    /// image and moves it to its position on the page.
    pub(crate) fn unit_square_matrix(self) -> [f32; 6] {
        match self {
            Self::Upright => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            Self::FlipHorizontal => [-1.0, 0.0, 0.0, 1.0, 1.0, 0.0],
            Self::Rotate180 => [-1.0, 0.0, 0.0, -1.0, 1.0, 1.0],
            Self::FlipVertical => [1.0, 0.0, 0.0, -1.0, 0.0, 1.0],
            Self::Transpose => [0.0, -1.0, -1.0, 0.0, 1.0, 1.0],
            Self::Rotate90 => [0.0, -1.0, 1.0, 0.0, 0.0, 1.0],
            Self::Transverse => [0.0, 1.0, 1.0, 0.0, 0.0, 0.0],
            Self::Rotate270 => [0.0, 1.0, -1.0, 0.0, 1.0, 0.0],
        }
    }

    /// The size of the upright image, given the size of the stored image. Width and height are
    /// swapped if the orientation includes a rotation by 90 degrees.
    fn upright_size(self, (width, height): (usize, usize)) -> (usize, usize) {
        match self {
            Self::Upright | Self::FlipHorizontal | Self::Rotate180 | Self::FlipVertical => {
                (width, height)
            }
            Self::Transpose | Self::Rotate90 | Self::Transverse | Self::Rotate270 => {
                (height, width)
            }
        }
    }
}

/// The color space of a JPEG file that can be embedded without re-encoding.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum JpegColor {
    Grey,
    Rgb,
}

impl JpegColor {
    fn components(self) -> usize {
        match self {
            Self::Grey => 1,
            Self::Rgb => 3,
        }
    }

    fn color_space(self) -> &'static str {
        match self {
            Self::Grey => "DeviceGray",
            Self::Rgb => "DeviceRGB",
        }
    }
}

/// A JPEG file that can be embedded in a PDF without re-encoding. Its metadata is removed.
#[derive(Debug, Clone, PartialEq, PartialOrd)]
pub(crate) struct JpegFile {
    data: Vec<u8>,
    width: usize,
    height: usize,
    color: JpegColor,
}

/// The contents of the frame header (SOF segment).
struct Frame {
    width: usize,
    height: usize,
    component_ids: Vec<u8>,
}

const SOI: u8 = 0xD8;
const EOI: u8 = 0xD9;
const SOS: u8 = 0xDA;
const APP0: u8 = 0xE0;
const APP14: u8 = 0xEE;

impl JpegFile {
    /// Parses `file` and copies only the segments that are needed to decode the image.
    ///
    /// This removes EXIF and XMP data, comments, thumbnails, color profiles, all other application
    /// segments and any data after the end of the image. Dropping the color profile does not
    /// change the result, because PDF viewers use the `/ColorSpace` of the image XObject instead.
    ///
    /// Returns `None` if the file cannot be embedded and the image has to be re-encoded from its
    /// pixels. This is the case if the file
    ///
    /// - is damaged or truncated,
    /// - is neither a baseline nor a progressive JPEG,
    /// - does not have 8 bits per sample, or
    /// - uses colors that PDF viewers may interpret differently: CMYK, YCCK, or RGB that is not
    ///   declared by an Adobe marker.
    pub(crate) fn parse(file: &[u8]) -> Option<Self> {
        let mut rest = file.strip_prefix(&[0xFF, SOI])?;
        let mut data = Vec::with_capacity(file.len());
        data.extend([0xFF, SOI]);
        let mut frame: Option<Frame> = None;
        let mut has_jfif = false;
        let mut adobe_transform = None;
        let mut has_scan = false;

        loop {
            rest = rest.strip_prefix(&[0xFF])?;
            // The JPEG format allows any number of 0xFF fill bytes before a marker.
            while let Some(after_fill) = rest.strip_prefix(&[0xFF]) {
                rest = after_fill;
            }
            let (&marker, after_marker) = rest.split_first()?;
            rest = after_marker;
            if marker == EOI {
                data.extend([0xFF, EOI]);
                break;
            }

            let length = usize::from(u16::from_be_bytes(*rest.first_chunk::<2>()?));
            let segment = rest.get(..length)?;
            let payload = segment.get(2..)?;
            rest = rest.get(length..)?;
            match marker {
                APP0 if payload.starts_with(b"JFIF\0") => {
                    has_jfif = true;
                    // Keep the version and the pixel density (12 bytes). The two zeros are the
                    // width and height of the thumbnail, which is removed.
                    data.extend([0xFF, APP0, 0, 16]);
                    data.extend(payload.get(..12)?);
                    data.extend([0, 0]);
                }
                APP14 if payload.starts_with(b"Adobe") => {
                    let payload = payload.first_chunk::<12>()?;
                    adobe_transform = payload.last().copied();
                    data.extend([0xFF, APP14, 0, 14]);
                    data.extend(payload);
                }
                // Remove all other application segments (APP0 to APP15) and comments (COM).
                0xE0..=0xEF | 0xFE => {}
                // SOF0 (baseline) and SOF2 (progressive).
                0xC0 | 0xC2 => {
                    if frame.replace(read_frame(payload)?).is_some() {
                        return None;
                    }
                    push_segment(&mut data, marker, segment);
                }
                // DHT (Huffman tables), DQT (quantization tables) and DRI (restart interval).
                0xC4 | 0xDB | 0xDD => push_segment(&mut data, marker, segment),
                SOS => {
                    frame.as_ref()?;
                    has_scan = true;
                    push_segment(&mut data, marker, segment);
                    let (scan, after_scan) = rest.split_at_checked(scan_length(rest)?)?;
                    data.extend_from_slice(scan);
                    rest = after_scan;
                }
                // Lossless, hierarchical and arithmetic-coded JPEG files, which PDF viewers may
                // not support, and markers that are not valid at this position.
                _ => return None,
            }
        }

        let frame = frame.filter(|_| has_scan)?;
        // Three components can be either YCbCr or RGB. An Adobe marker states which one it is
        // (1 = YCbCr, 0 = RGB). Without it, decoders guess from the JFIF marker and the component
        // IDs. Only accept the combinations that all decoders interpret in the same way. See the
        // `/ColorTransform` parameter in ISO 32000-1, 7.4.8.
        let color = match (frame.component_ids.as_slice(), adobe_transform) {
            ([_], _) => JpegColor::Grey,
            ([_, _, _], Some(1)) => JpegColor::Rgb,
            ([_, _, _], Some(0)) if !has_jfif => JpegColor::Rgb,
            ([_, _, _], None) if has_jfif || frame.component_ids != b"RGB" => JpegColor::Rgb,
            _ => return None,
        };
        Some(JpegFile {
            data,
            width: frame.width,
            height: frame.height,
            color,
        })
    }

    /// The JPEG file without its metadata.
    #[cfg(all(
        feature = "images",
        feature = "js-sys",
        target_arch = "wasm32",
        not(any(target_env = "p1", target_env = "p2"))
    ))]
    pub(crate) fn data(&self) -> &[u8] {
        &self.data
    }
}

fn push_segment(data: &mut Vec<u8>, marker: u8, segment: &[u8]) {
    data.extend([0xFF, marker]);
    data.extend_from_slice(segment);
}

/// Parses the payload of a frame header (SOF segment). Returns `None` if the image does not have
/// 8 bits per sample, if its width or height is 0, or if the length of the header is wrong.
fn read_frame(payload: &[u8]) -> Option<Frame> {
    let (&[precision, h1, h0, w1, w0, count], components) = payload.split_first_chunk::<6>()?;
    let height = usize::from(u16::from_be_bytes([h1, h0]));
    let width = usize::from(u16::from_be_bytes([w1, w0]));
    let (components, trailing) = components.as_chunks::<3>();
    if precision != 8
        || width == 0
        || height == 0
        || components.len() != usize::from(count)
        || !trailing.is_empty()
    {
        return None;
    }
    Some(Frame {
        width,
        height,
        component_ids: components.iter().map(|[id, _, _]| *id).collect(),
    })
}

/// Returns the length of the compressed image data at the start of `data`, which ends at the next
/// marker. Returns `None` if there is no such marker, because the file is truncated.
fn scan_length(data: &[u8]) -> Option<usize> {
    // Two sequences look like a marker but belong to the compressed data: `FF 00` is an escaped
    // 0xFF byte, and `FF D0` to `FF D7` are restart markers.
    data.windows(2)
        .position(|pair| matches!(pair, [0xFF, next] if !matches!(next, 0x00 | 0xD0..=0xD7)))
}

/// A hash of the size, the pixel format and the samples of an image, to detect modifications.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct PixelDigest(u64);

impl PixelDigest {
    /// Returns `None` for 16-bit and float images, which are never decoded from a JPEG file.
    fn of(image: &RawImage) -> Option<Self> {
        let samples = match &image.pixels {
            RawImageData::U8(samples) => samples,
            RawImageData::U16(_) | RawImageData::F32(_) => return None,
        };
        // `DefaultHasher::new` always uses the same keys, so the hash can be stored in JSON. The
        // algorithm may change between Rust versions. The hash then no longer matches, and the
        // image is re-encoded from its pixels.
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for size in [image.width, image.height] {
            hasher.write(&(size as u64).to_le_bytes());
        }
        hasher.write(&[image.data_format as u8]);
        hasher.write(samples);
        Some(PixelDigest(hasher.finish()))
    }
}

/// The JPEG file that a [`RawImage`] was decoded from, stored in
/// [`RawImage::jpeg`](crate::RawImage::jpeg).
///
/// When the document is saved, this file is embedded in the PDF, so the image does not lose
/// quality by being compressed a second time.
///
/// Metadata such as EXIF (which can contain the GPS position of a photo), XMP, comments and
/// thumbnails is removed. Only the EXIF orientation is kept: the pixels in the file are not
/// rotated, instead the PDF rotates the image when it is drawn.
///
/// The file is only used while the [`RawImage`] is unmodified. If its pixels, size or pixel format
/// have changed since decoding, the image is encoded from its pixels instead.
///
/// Serialized as `{"data": "<base64>", "orientation": 1, "pixels": "<hash>"}`, where `orientation`
/// is the EXIF value and `pixels` is a hash of the decoded pixels.
#[derive(Debug, Clone, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "JpegSourceWire", into = "JpegSourceWire")]
pub struct JpegSource {
    file: JpegFile,
    orientation: ImageOrientation,
    pixels: PixelDigest,
}

impl JpegSource {
    /// Links `file` to `image`, which has to be the decoded `file` with `orientation` applied.
    /// Returns `None` if the size of `image` does not match.
    #[cfg(feature = "images")]
    pub(crate) fn new(
        file: JpegFile,
        orientation: ImageOrientation,
        image: &RawImage,
    ) -> Option<Self> {
        let pixels = PixelDigest::of(image)?;
        let source = JpegSource {
            file,
            orientation,
            pixels,
        };
        source.has_size_of(image).then_some(source)
    }

    fn has_size_of(&self, image: &RawImage) -> bool {
        let stored = (self.file.width, self.file.height);
        self.orientation.upright_size(stored) == (image.width, image.height)
    }

    /// Returns whether `image` is unmodified since it was decoded from this file.
    pub(crate) fn shows(&self, image: &RawImage) -> bool {
        self.has_size_of(image) && PixelDigest::of(image) == Some(self.pixels)
    }

    /// The orientation that has to be applied when the PDF draws this file.
    pub(crate) fn orientation(&self) -> ImageOrientation {
        self.orientation
    }

    /// The size of the decoded pixels in bytes.
    #[cfg(feature = "images")]
    pub(crate) fn uncompressed_size(&self) -> usize {
        self.file
            .width
            .saturating_mul(self.file.height)
            .saturating_mul(self.file.color.components())
    }

    /// Creates the image XObject. `/Width` and `/Height` are those of the JPEG file, before the
    /// orientation is applied. `interpolate` is [`RawImage::interpolate`].
    pub(crate) fn to_stream(&self, interpolate: bool) -> lopdf::Stream {
        use lopdf::Object::{Boolean, Integer, Name};
        let dict = lopdf::Dictionary::from_iter(vec![
            ("Type", Name("XObject".into())),
            ("Subtype", Name("Image".into())),
            ("Width", Integer(self.file.width as i64)),
            ("Height", Integer(self.file.height as i64)),
            ("BitsPerComponent", Integer(8)),
            ("ColorSpace", Name(self.file.color.color_space().into())),
            ("Interpolate", Boolean(interpolate)),
            ("Filter", Name("DCTDecode".into())),
        ]);
        lopdf::Stream::new(dict, self.file.data.clone()).with_compression(false)
    }
}

/// The JSON format of [`JpegSource`]. The hash is a hexadecimal string, because JavaScript cannot
/// represent all 64-bit integers exactly.
#[derive(Serialize, Deserialize)]
struct JpegSourceWire {
    data: String,
    orientation: u8,
    pixels: String,
}

impl From<JpegSource> for JpegSourceWire {
    fn from(source: JpegSource) -> Self {
        use base64::Engine;
        JpegSourceWire {
            data: base64::prelude::BASE64_STANDARD.encode(&source.file.data),
            orientation: source.orientation.to_exif(),
            pixels: format!("{:016x}", source.pixels.0),
        }
    }
}

impl TryFrom<JpegSourceWire> for JpegSource {
    type Error = String;

    fn try_from(wire: JpegSourceWire) -> Result<Self, String> {
        use base64::Engine;
        let data = base64::prelude::BASE64_STANDARD
            .decode(&wire.data)
            .map_err(|e| format!("JPEG data base64: {e}"))?;
        Ok(JpegSource {
            // The JSON may come from an untrusted source, so validate the file and strip its
            // metadata again.
            file: JpegFile::parse(&data)
                .ok_or_else(|| "JPEG data that cannot be written into a PDF".to_string())?,
            orientation: ImageOrientation::from_exif(wire.orientation)
                .ok_or_else(|| format!("no EXIF orientation: {}", wire.orientation))?,
            pixels: u64::from_str_radix(&wire.pixels, 16)
                .map(PixelDigest)
                .map_err(|e| format!("hash of the pixels: {e}"))?,
        })
    }
}

#[cfg(test)]
#[path = "jpeg_test.rs"]
mod tests;
