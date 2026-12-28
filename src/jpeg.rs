//! JPEG files that are written into the PDF as they are.
//!
//! PDF viewers decode JPEG themselves (`/Filter /DCTDecode`, ISO 32000-1, 7.4.8), so a photo does
//! not have to be encoded again. [`JpegFile`] reads the structure of a file, never its picture:
//! it decides whether a viewer shows it with the colors that the decoder of this crate sees, and
//! copies what decoding needs. [`JpegSource`] ties such a file to the pixels it was decoded to.

use std::hash::Hasher;

use serde_derive::{Deserialize, Serialize};

use crate::image_types::{RawImage, RawImageData};

/// How the stored picture has to be turned to be upright: the EXIF orientation of a photo.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(crate) enum ImageOrientation {
    /// 1: stored upright.
    #[default]
    Upright,
    /// 2: mirror left and right.
    FlipHorizontal,
    /// 3: half a turn.
    Rotate180,
    /// 4: mirror top and bottom.
    FlipVertical,
    /// 5: mirror along the diagonal from the top left.
    Transpose,
    /// 6: a quarter turn clockwise.
    Rotate90,
    /// 7: mirror along the diagonal from the top right.
    Transverse,
    /// 8: a quarter turn counter-clockwise.
    Rotate270,
}

impl ImageOrientation {
    /// The orientation with this EXIF number, 1 to 8.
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

    /// The matrix that turns the stored picture inside the unit square that PDF paints images
    /// into, so that it is upright. It comes before the matrix that places the image.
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

    /// The size of the upright picture for a stored size.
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

/// The colors of a JPEG file that is written as it is.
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

/// A JPEG file that every PDF viewer can decode, without its metadata.
#[derive(Debug, Clone, PartialEq, PartialOrd)]
pub(crate) struct JpegFile {
    data: Vec<u8>,
    width: usize,
    height: usize,
    color: JpegColor,
}

/// What the frame header (SOF) says.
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
    /// Reads the segments of `file` and copies those that decoding needs.
    ///
    /// Left out are EXIF, XMP, comments, thumbnails, color profiles, all other application
    /// segments, and whatever follows the end of the picture. Viewers ignore a color profile
    /// inside the JPEG: the `/ColorSpace` of the image decides.
    ///
    /// `None` means that the picture has to be encoded again: the file is damaged or cut off, is
    /// neither baseline nor progressive, has another sample depth than 8 bits, or has colors that
    /// a PDF viewer may read in another way (CMYK, YCCK, and RGB without an Adobe marker).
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
            // Any number of fill bytes may precede a marker.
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
                    // The version and the density. A thumbnail may follow: it is left out.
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
                // The other application segments, and comments.
                0xE0..=0xEF | 0xFE => {}
                // Baseline and progressive.
                0xC0 | 0xC2 => {
                    if frame.replace(read_frame(payload)?).is_some() {
                        return None;
                    }
                    push_segment(&mut data, marker, segment);
                }
                // Huffman tables, quantization tables, restart interval.
                0xC4 | 0xDB | 0xDD => push_segment(&mut data, marker, segment),
                SOS => {
                    frame.as_ref()?;
                    has_scan = true;
                    push_segment(&mut data, marker, segment);
                    let (scan, after_scan) = rest.split_at_checked(scan_length(rest)?)?;
                    data.extend_from_slice(scan);
                    rest = after_scan;
                }
                // Lossless, hierarchical and arithmetic coded files, and markers that have no
                // business here.
                _ => return None,
            }
        }

        let frame = frame.filter(|_| has_scan)?;
        // The rules of ISO 32000-1, 7.4.8 for /ColorTransform, as far as decoders agree on them.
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

    /// The bytes of the file.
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

/// The payload of a frame header. `None` for a depth other than 8 bits, an empty picture and a
/// header of the wrong length.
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

/// The number of bytes of entropy-coded data at the start of `data`, up to the next marker.
/// `None` when no marker ends it.
fn scan_length(data: &[u8]) -> Option<usize> {
    // `FF 00` is a data byte FF, `FF D0` to `FF D7` are restart markers inside the scan.
    data.windows(2)
        .position(|pair| matches!(pair, [0xFF, next] if !matches!(next, 0x00 | 0xD0..=0xD7)))
}

/// Identifies the pixels of an image: a hash of size, channel layout and samples.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct PixelDigest(u64);

impl PixelDigest {
    /// `None` for samples that no JPEG decodes to.
    fn of(image: &RawImage) -> Option<Self> {
        let samples = match &image.pixels {
            RawImageData::U8(samples) => samples,
            RawImageData::U16(_) | RawImageData::F32(_) => return None,
        };
        // Its keys are fixed. If another version of Rust hashes differently, an image that went
        // through JSON is encoded again.
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for size in [image.width, image.height] {
            hasher.write(&(size as u64).to_le_bytes());
        }
        hasher.write(&[image.data_format as u8]);
        hasher.write(samples);
        Some(PixelDigest(hasher.finish()))
    }
}

/// The JPEG file that a [`RawImage`] was decoded from, for
/// [`RawImage::jpeg`](crate::RawImage::jpeg).
///
/// It is written into the PDF instead of the pixels, so the photo is not compressed a second
/// time. EXIF data (such as the place where a photo was taken), XMP, comments and thumbnails are
/// not part of it. How the camera was held is kept, and the PDF turns the picture when it draws
/// it.
///
/// It only counts for the pixels it was decoded to. When they, the size or the layout of the
/// image change in any way, the image is encoded from its pixels.
///
/// Serialized as `{"data": "<base64>", "orientation": 1, "pixels": "<hash>"}`.
#[derive(Debug, Clone, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "JpegSourceWire", into = "JpegSourceWire")]
pub struct JpegSource {
    file: JpegFile,
    orientation: ImageOrientation,
    pixels: PixelDigest,
}

impl JpegSource {
    /// Ties `file` to the pixels of `image`, which are `file` decoded and turned by `orientation`.
    /// `None` when the sizes contradict that.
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

    /// Whether `image` still has the pixels that this file was decoded to.
    pub(crate) fn shows(&self, image: &RawImage) -> bool {
        self.has_size_of(image) && PixelDigest::of(image) == Some(self.pixels)
    }

    /// How the PDF has to turn the picture.
    pub(crate) fn orientation(&self) -> ImageOrientation {
        self.orientation
    }

    /// The size of the picture in bytes, uncompressed.
    #[cfg(feature = "images")]
    pub(crate) fn uncompressed_size(&self) -> usize {
        self.file
            .width
            .saturating_mul(self.file.height)
            .saturating_mul(self.file.color.components())
    }

    /// The image XObject. Its size is that of the stored picture.
    pub(crate) fn to_stream(&self) -> lopdf::Stream {
        use lopdf::Object::{Boolean, Integer, Name};
        let dict = lopdf::Dictionary::from_iter(vec![
            ("Type", Name("XObject".into())),
            ("Subtype", Name("Image".into())),
            ("Width", Integer(self.file.width as i64)),
            ("Height", Integer(self.file.height as i64)),
            ("BitsPerComponent", Integer(8)),
            ("ColorSpace", Name(self.file.color.color_space().into())),
            ("Interpolate", Boolean(false)),
            ("Filter", Name("DCTDecode".into())),
        ]);
        lopdf::Stream::new(dict, self.file.data.clone()).with_compression(false)
    }
}

/// Wire format of [`JpegSource`]. The hash is text, as JavaScript rounds large numbers.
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
            // The file is checked and cleaned again: it may come from anywhere.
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
