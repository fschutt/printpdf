# printpdf-wasm

The browser build of [printpdf](https://github.com/fschutt/printpdf). It has no code of its own.
It re-exports the `Pdf_*` functions of `printpdf::wasm::api`, and `wasm-pack` builds them into a
WebAssembly module.

Build the package from the repository root:

```sh
wasm-pack build printpdf-wasm --target web --out-name printpdf
```

The package is written to `printpdf-wasm/pkg`. `--out-name printpdf` names the files
`printpdf.js` and `printpdf_bg.wasm`, as the demo and `docs/API.md` expect.

Features of printpdf are features of this crate, under the same names. Pass them after the
options of wasm-pack, for example `--no-default-features --features "html,js-sys,png,jpeg"`. The
async functions need the feature `js-sys`. `html_multithreaded` and `rayon` need threads and are
not available.

Without wasm-pack, build the crate for `wasm32-unknown-unknown`. The module is
`printpdf_wasm.wasm`. Run `wasm-bindgen` on it.

The functions are described in [docs/API.md](../docs/API.md).

printpdf itself lists only the crate type `rlib`, so crates that depend on printpdf do not
link a shared library.
