# printpdf-wasm

The browser build of [printpdf](https://github.com/fschutt/printpdf). It holds no code of its own. It links the `Pdf_*` functions of `printpdf::wasm::api` into a WebAssembly module.

Build the package from the repository root:

```sh
wasm-pack build printpdf-wasm --target web --out-name printpdf
```

`--out-name printpdf` writes `printpdf.js` and `printpdf_bg.wasm`, the names the demo and `docs/API.md` use. Pass the features of printpdf you want after the options of wasm-pack, for example `--no-default-features --features "html,js-sys,png,jpeg"`.

The functions are described in [docs/API.md](../docs/API.md).

printpdf itself lists only the crate type `rlib`. A shared library there was built for every crate that depends on printpdf and nobody used it.
