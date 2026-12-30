//! Transformation matrices.
//!
//! PDF describes a transformation with six numbers `[a b c d e f]`. A point `(x, y)` is moved to
//! `(a*x + c*y + e, b*x + d*y + f)`. So `[1 0 0 1 e f]` moves by `(e, f)`, `[sx 0 0 sy 0 0]`
//! scales, and `[cos sin -sin cos 0 0]` rotates counter-clockwise (y points up).
//!
//! Two matrices exist in a content stream:
//!
//! - [`CurTransMat`], the *current transformation matrix*, set with `Op::SetTransformationMatrix`
//!   (`cm`). It applies to everything drawn afterwards and is multiplied with the matrix that is
//!   already active, so wrap it in `Op::SaveGraphicsState` / `Op::RestoreGraphicsState`.
//! - [`TextMatrix`], set with `Op::SetTextMatrix` (`Tm`). It positions the text of a text
//!   section on top of the current transformation matrix and replaces the previous text
//!   matrix instead of multiplying with it.
//!
//! The variants build the six numbers for the common cases; `Raw` takes them directly.
//!
//! ```
//! use printpdf::*;
//!
//! let m = CurTransMat::Translate(Pt(10.0), Pt(20.0));
//! assert_eq!(m.as_array(), [1.0, 0.0, 0.0, 1.0, 10.0, 20.0]);
//!
//! let ops = vec![
//!     Op::SaveGraphicsState,
//!     Op::SetTransformationMatrix { matrix: CurTransMat::Scale(2.0, 2.0) },
//!     // ... drawing here is twice as large ...
//!     Op::RestoreGraphicsState,
//! ];
//! # assert_eq!(ops.len(), 3);
//! ```

use serde_derive::{Deserialize, Serialize};

use crate::units::Pt;

/// The current transformation matrix (CTM) of the graphics state, written with the `cm`
/// operator by `Op::SetTransformationMatrix`.
///
/// Each use is multiplied with the matrix that is already active, so transformations add up.
/// The effect lasts until the graphics state is restored with `Op::RestoreGraphicsState`;
/// put `Op::SaveGraphicsState` before it. Angles are in degrees and rotate counter-clockwise.
///
/// Serialized to JSON as `{"type": "<variant in kebab-case>", "data": ...}`.
#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "type", content = "data")]
pub enum CurTransMat {
    /// Moves the origin by (x, y), measured in the current coordinate system.
    Translate(Pt, Pt),
    /// Rotates by the angle in degrees (counter-clockwise) around the current origin `(0, 0)`.
    Rotate(f32),
    /// Rotates by the angle in degrees (counter-clockwise), then moves the origin to (x, y).
    TranslateRotate(Pt, Pt, f32),
    /// Scales x and y by the given factors; 1.0 is no change.
    Scale(f32, f32),
    /// The six numbers `[a b c d e f]` of the PDF matrix.
    Raw([f32; 6]),
    /// Leaves everything as it is (`[1 0 0 1 0 0]`).
    Identity,
}

impl PartialEq for CurTransMat {
    fn eq(&self, other: &Self) -> bool {
        self.as_array() == other.as_array()
    }
}

impl CurTransMat {
    /// The matrix as a CSS `matrix(a b c d e f)` value.
    pub fn as_css_val(&self) -> String {
        crate::xml::matrix(self.as_array())
    }

    /// Multiplies two matrices given as `[a b c d e f]`. The result applies `a` first and then
    /// `b`.
    pub fn combine_matrix(a: [f32; 6], b: [f32; 6]) -> [f32; 6] {
        let [a0, a1, a2, a3, a4, a5] = a;
        let [b0, b1, b2, b3, b4, b5] = b;
        [
            a0 * b0 + a1 * b2,
            a0 * b1 + a1 * b3,
            a2 * b0 + a3 * b2,
            a2 * b1 + a3 * b3,
            a4 * b0 + a5 * b2 + b4,
            a4 * b1 + a5 * b3 + b5,
        ]
    }
}

/// The text matrix, written with the `Tm` operator by `Op::SetTextMatrix`. It sets where the
/// next text is drawn and how it is rotated or scaled.
///
/// Unlike [`CurTransMat`] it replaces the previous text matrix, including any position set
/// by an earlier `Op::SetTextCursor`, and is applied on top of the current transformation
/// matrix. Because the position is replaced too, there is no rotate-only variant: use
/// [`TextMatrix::TranslateRotate`]. For spacing between words and characters use
/// `Op::SetWordSpacing` and `Op::SetCharacterSpacing`.
#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TextMatrix {
    /// Puts the text position at (x, y), measured from the lower left corner of the page (in
    /// the current coordinate system). Like `Op::SetTextCursor`, but absolute.
    Translate(Pt, Pt),
    /// Rotates the text by the angle in degrees (counter-clockwise) and puts its position at
    /// (x, y), measured from the lower left corner of the page (in the current coordinate
    /// system).
    TranslateRotate(Pt, Pt, f32),
    /// The six numbers `[a b c d e f]` of the PDF matrix.
    Raw([f32; 6]),
}

impl PartialEq for TextMatrix {
    fn eq(&self, other: &Self) -> bool {
        self.as_array() == other.as_array()
    }
}

impl TextMatrix {
    /// The matrix as a CSS `matrix(a b c d e f)` value. With `invert_y` the vertical
    /// translation `f` is negated, to convert from PDF's upward y axis to CSS's downward one.
    pub fn as_css_val(&self, invert_y: bool) -> String {
        let mut m = self.as_array();
        if invert_y {
            m[5] = -m[5];
        }
        crate::xml::matrix(m)
    }

    /// The six numbers `[a b c d e f]` of the matrix, as written to the PDF.
    pub fn as_array(&self) -> [f32; 6] {
        use self::TextMatrix::*;
        match self {
            Translate(x, y) => {
                // 1 0 0 1 x y cm
                [1.0, 0.0, 0.0, 1.0, x.0, y.0]
            }
            Raw(r) => *r,
            TranslateRotate(x, y, rot) => {
                let rad = (360.0 - rot).to_radians();
                [rad.cos(), -rad.sin(), rad.sin(), rad.cos(), x.0, y.0] /* cos sin -sin cos x y
                                                                         * cm */
            }
        }
    }
}

impl CurTransMat {
    /// The six numbers `[a b c d e f]` of the matrix, as written to the PDF.
    pub fn as_array(&self) -> [f32; 6] {
        use self::CurTransMat::*;
        match self {
            Translate(x, y) => {
                // 1 0 0 1 x y cm
                [1.0, 0.0, 0.0, 1.0, x.0, y.0]
            }
            TranslateRotate(x, y, rot) => {
                let rad = (360.0 - rot).to_radians();
                [rad.cos(), -rad.sin(), rad.sin(), rad.cos(), x.0, y.0] /* cos sin -sin cos x y
                                                                         * cm */
            }
            Rotate(rot) => {
                // cos sin -sin cos 0 0 cm
                let rad = (360.0 - rot).to_radians();
                [rad.cos(), -rad.sin(), rad.sin(), rad.cos(), 0.0, 0.0]
            }
            Raw(r) => *r,
            Scale(x, y) => {
                // x 0 0 y 0 0 cm
                [*x, 0.0, 0.0, *y, 0.0, 0.0]
            }
            Identity => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        }
    }
}

#[test]
fn combine_matrix_applies_a_then_b() {
    let translate = [1.0, 0.0, 0.0, 1.0, 10.0, 20.0];
    let scale = [2.0, 0.0, 0.0, 3.0, 0.0, 0.0];
    // Scale after translating scales the translation too.
    assert_eq!(
        CurTransMat::combine_matrix(translate, scale),
        [2.0, 0.0, 0.0, 3.0, 20.0, 60.0]
    );
    // Translating after scaling leaves the translation alone.
    assert_eq!(
        CurTransMat::combine_matrix(scale, translate),
        [2.0, 0.0, 0.0, 3.0, 10.0, 20.0]
    );
}

#[test]
fn test_ctm_translate() {
    use self::*;

    // test that the translation matrix look like what PDF expects
    let ctm_trans = CurTransMat::Translate(Pt(150.0), Pt(50.0));
    let ctm_trans_arr: [f32; 6] = ctm_trans.as_array();
    assert_eq!([1.0_f32, 0.0, 0.0, 1.0, 150.0, 50.0], ctm_trans_arr);

    let ctm_scale = CurTransMat::Scale(2.0, 4.0);
    let ctm_scale_arr: [f32; 6] = ctm_scale.as_array();
    assert_eq!([2.0_f32, 0.0, 0.0, 4.0, 0.0, 0.0], ctm_scale_arr);

    let ctm_rot = CurTransMat::Rotate(30.0);
    let ctm_rot_arr: [f32; 6] = ctm_rot.as_array();
    assert_eq!(
        [0.8660253, 0.5000002, -0.5000002, 0.8660253, 0.0, 0.0],
        ctm_rot_arr
    );
}
