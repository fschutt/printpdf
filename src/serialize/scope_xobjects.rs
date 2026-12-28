//! The XObjects of one resource dictionary (of the document or of a form), and the decision how
//! each image is written.

use std::collections::BTreeMap;

use crate::{
    image_types::{ImageOptimizationOptions, RawImage},
    jpeg::JpegSource,
    matrix::CurTransMat,
    XObject, XObjectId, XObjectTransform,
};

/// The XObjects of one resource dictionary.
///
/// An image is either written as the JPEG file it was decoded from, or encoded from its pixels. The
/// pixels are upright, but the JPEG file may have to be rotated by the PDF. The image stream and
/// the matrix that draws it therefore have to agree, so the decision is made once, in `new`.
pub(crate) struct ScopeXObjects<'a> {
    pub map: &'a BTreeMap<XObjectId, XObject>,
    jpegs: BTreeMap<&'a XObjectId, &'a JpegSource>,
}

impl<'a> ScopeXObjects<'a> {
    pub fn new(
        map: &'a BTreeMap<XObjectId, XObject>,
        options: Option<&ImageOptimizationOptions>,
    ) -> Self {
        let jpegs = map
            .iter()
            .filter_map(|(id, xobject)| match xobject {
                XObject::Image(image) => Some((id, original_jpeg(image, options)?)),
                XObject::Form(_) | XObject::External(_) => None,
            })
            .collect();
        ScopeXObjects { map, jpegs }
    }

    /// The JPEG file to embed for the image `id`, or `None` if it is encoded from its pixels.
    pub fn jpeg(&self, id: &XObjectId) -> Option<&'a JpegSource> {
        self.jpegs.get(id).copied()
    }

    /// The matrix (`cm` operator) that places the XObject `id` on the page. It is written before
    /// the operator that draws the XObject (`Do`).
    pub fn placement_matrix(&self, id: &XObjectId, transform: &XObjectTransform) -> [f32; 6] {
        // `no_auto_scale`: parsed content already carries its placement in its own matrix ops.
        let size = if transform.no_auto_scale {
            None
        } else {
            self.map.get(id).and_then(XObject::get_width_height)
        };
        let placement = transform.placement_matrix(size);
        match self.jpeg(id) {
            // `placement` is calculated for the upright image, so the orientation of the JPEG
            // file has to be applied first.
            Some(jpeg) => {
                CurTransMat::combine_matrix(jpeg.orientation().unit_square_matrix(), placement)
            }
            None => placement,
        }
    }
}

/// Returns the JPEG file that `image` was decoded from, if `image` is unmodified and `options`
/// allow embedding the file.
fn original_jpeg<'a>(
    image: &'a RawImage,
    options: Option<&ImageOptimizationOptions>,
) -> Option<&'a JpegSource> {
    let jpeg = image.jpeg.as_ref()?;
    // Without the `images` feature, images cannot be re-encoded and the options are ignored.
    #[cfg(feature = "images")]
    if options.is_some_and(|options| options.needs_encoding(image, jpeg)) {
        return None;
    }
    #[cfg(not(feature = "images"))]
    let _ = options;
    jpeg.shows(image).then_some(jpeg)
}
