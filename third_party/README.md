# Third-party files

## foxit-fonts

These are TrueType fonts for the 14 standard PDF fonts: Times, Helvetica, Courier, Symbol and ZapfDingbats. They are made from the Foxit fonts of PDFium. PDFium and pdf.js draw the standard fonts with them. `LICENSE` is their license (BSD-3-Clause).

printpdf uses them twice:

- The standard-font metrics are measured from them. These are the advance width of each one-byte code and a few values of the whole font. They are written to `src/font/base14/metrics.rs`, which names the source.
- The feature `include_base_fonts` embeds the fonts in PDF/A and PDF/X files, where every font must be embedded. They have the same widths as the metrics.

printpdf has no other data of the standard fonts. It does not read Adobe's AFM files.

`scripts/gen_base14_fonts.py` is the one script that writes both. It reads the files that pdf.js ships (pdfjs-dist 3.0.279, `standard_fonts`) and checks their SHA-256.

- It keeps the glyphs of the one-byte codes of each standard font.
- It converts the outlines from CFF to TrueType without hints.
- It writes the license into the `name` table.
- The font name is the Foxit one, for example `FoxitSans-Bold` for Helvetica-Bold.

The widths are those of the Foxit glyphs. The outlines are not scaled.

The widths equal Adobe's widths for the standard fonts (the Core 14 AFM files) except for 16 of 3,007 codes:

- `five` (0x35), Helvetica-BoldOblique: 528 (Adobe 556)
- `at` (0x40):
  - Helvetica-Bold and Helvetica-BoldOblique: 1072 (Adobe 975)
  - Helvetica-Oblique: 1116 (Adobe 1015)
- `Euro` (0x80):
  - Times-Roman and Times-Bold: 722 (Adobe 500)
  - Times-BoldItalic: 667 (Adobe 500)
  - Helvetica and Helvetica-Oblique: 667 (Adobe 556)
  - Helvetica-Bold and Helvetica-BoldOblique: 722 (Adobe 556)
- `guilsinglleft` (0x8b), Helvetica-Oblique: 350 (Adobe 333)
- `guilsinglright` (0x9b), Helvetica: 366 (Adobe 333)
- `guillemotleft` (0xab), Helvetica: 612 (Adobe 556)
- `guillemotright` (0xbb), Helvetica: 612 (Adobe 556)
- `oslash` (0xf8), Helvetica-BoldOblique: 519 (Adobe 611)

The values of the whole font come from the Foxit fonts too. Some are measured from the glyphs, because the header of a Foxit file is wrong. The bounding box is the union of the bounds of all glyphs. A font is fixed pitch when all its widths are equal. The script lists the rest.

A viewer may draw a standard font with Adobe's widths. Text with one of the 16 codes is then a little longer or shorter than printpdf measured.

The tests in `src/font/base14.rs` read the fonts and check the tables (`cargo test`). With `--features include_base_fonts` they also check the glyphs and the `cmap`.
