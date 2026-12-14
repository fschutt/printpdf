//! The browser build of printpdf.
//!
//! The `Pdf_*` functions are defined in [`printpdf::wasm::api`] and marked for `wasm-bindgen`
//! there. This crate re-exports them and builds as a `cdylib`, which `wasm-pack` turns into a
//! package for the browser. printpdf itself builds as an `rlib` only.
//!
//! ```text
//! wasm-pack build printpdf-wasm --target web --out-name printpdf
//! ```
//!
//! `--out-name printpdf` names the files `printpdf.js` and `printpdf_bg.wasm`.

pub use printpdf::wasm::api::*;
