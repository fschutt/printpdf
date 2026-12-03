# Third-party files

## foxit-fonts

TrueType fonts for the 14 standard PDF fonts (Times, Helvetica, Courier, Symbol, ZapfDingbats),
made from the Foxit fonts of PDFium, which PDFium and pdf.js draw the standard fonts with.
`LICENSE` is their license (BSD-3-Clause). printpdf uses them twice:

- The metrics of the standard fonts, which printpdf measures text with, are measured from the
  Foxit fonts: the advance width of the glyph of each one-byte code and a few values of the whole
  font. They are written to `src/font/base14/metrics.rs`, which names the source. printpdf has no
  other data of the standard fonts and does not read Adobe's AFM files.
- With the feature `include_base_fonts`, printpdf embeds these fonts in PDF/A and PDF/X files,
  where every font must be embedded. They have the same widths as the metrics.

`scripts/gen_base14_fonts.py` is the one script that writes both, from the files that pdf.js ships
(pdfjs-dist 3.0.279, `standard_fonts`; the script checks their SHA-256). It keeps the glyphs of the
one-byte codes of each standard font, converts the outlines from CFF to TrueType without hints
and writes the license into the `name` table. The font name is the Foxit one (`FoxitSans-Bold`
for Helvetica-Bold). The widths are the widths of the Foxit glyphs, and the outlines are not
scaled.

The widths equal Adobe's widths of the standard fonts (the Core 14 AFM files) except for 16 of the
3,007 codes:

- `five` (0x35): 528 instead of 556 in Helvetica-BoldOblique
- `at` (0x40): 1072 instead of 975 in Helvetica-Bold and Helvetica-BoldOblique, 1116 instead of
  1015 in Helvetica-Oblique
- `Euro` (0x80): 722 instead of 500 in Times-Roman and Times-Bold, 667 instead of 500 in
  Times-BoldItalic, 667 instead of 556 in Helvetica and Helvetica-Oblique, 722 instead of 556 in
  Helvetica-Bold and Helvetica-BoldOblique
- `guilsinglleft` (0x8b): 350 instead of 333 in Helvetica-Oblique
- `guilsinglright` (0x9b): 366 instead of 333 in Helvetica
- `guillemotleft` (0xab) and `guillemotright` (0xbb): 612 instead of 556 in Helvetica
- `oslash` (0xf8): 519 instead of 611 in Helvetica-BoldOblique

The values of the whole font come from the Foxit fonts too. Some are measured from the glyphs
because the header of a Foxit file is wrong: the bounding box is the union of the bounds of all
glyphs, and a font is fixed pitch when all its widths are equal. The script lists the rest.

A viewer that draws a standard font with Adobe's widths advances by those, so text with one of the
16 codes is a little longer or shorter there than printpdf measured.

The tests in `src/font/base14.rs` read the fonts and check the tables (`cargo test`). With
`--features include_base_fonts` they also check the glyphs and the `cmap`.
