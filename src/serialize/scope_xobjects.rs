//! The XObjects of a resource scope and how their images are written.

use std::collections::BTreeMap;

use crate::{
    image_types::{ImageOptimizationOptions, RawImage},
    jpeg::JpegSource,
    matrix::CurTransMat,
    XObject, XObjectId, XObjectTransform,
};

/// The XObjects of a scope. It decides once for each image whether the JPEG file it was decoded
/// from is written or its pixels: the stream and the matrix that places it depend on that.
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

    /// The JPEG file that is written for the image `id`. `None` when its pixels are encoded.
    pub fn jpeg(&self, id: &XObjectId) -> Option<&'a JpegSource> {
        self.jpegs.get(id).copied()
    }

    /// The `cm` before the `Do` of the XObject `id`.
    pub fn placement_matrix(&self, id: &XObjectId, transform: &XObjectTransform) -> [f32; 6] {
        // `no_auto_scale`: parsed content already carries its placement in its own matrix ops.
        let size = if transform.no_auto_scale {
            None
        } else {
            self.map.get(id).and_then(XObject::get_width_height)
        };
        let placement = transform.placement_matrix(size);
        match self.jpeg(id) {
            // The size is that of the upright picture, so the stored one is turned first.
            Some(jpeg) => {
                CurTransMat::combine_matrix(jpeg.orientation().unit_square_matrix(), placement)
            }
            None => placement,
        }
    }
}

/// The JPEG file of `image`, if it still shows the pixels and `options` accept it.
fn original_jpeg<'a>(
    image: &'a RawImage,
    options: Option<&ImageOptimizationOptions>,
) -> Option<&'a JpegSource> {
    let jpeg = image.jpeg.as_ref()?;
    // Without the `images` feature the options are not used.
    #[cfg(feature = "images")]
    if options.is_some_and(|options| options.needs_encoding(image, jpeg)) {
        return None;
    }
    #[cfg(not(feature = "images"))]
    let _ = options;
    jpeg.shows(image).then_some(jpeg)
}
