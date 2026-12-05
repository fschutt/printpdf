//! The browser build of printpdf.
//!
//! The `Pdf_*` functions are defined in [`printpdf::wasm::api`] and marked for `wasm-bindgen` there.
//! This crate links them into a shared library, which `wasm-pack` turns into a package for the browser.
//! printpdf itself is built as an `rlib` only. Build the package with:
//!
//! ```text
//! wasm-pack build printpdf-wasm --target web --out-name printpdf
//! ```
//!
//! `--out-name printpdf` keeps the file names `printpdf.js` and `printpdf_bg.wasm`.

pub use printpdf::wasm::api::*;
