# Third-party files

## adobe-core14-afm

Adobe's Core 14 AFM files: the font metrics of the 14 standard PDF fonts (Times, Helvetica,
Courier, Symbol, ZapfDingbats), unchanged as Adobe distributed them (CRLF line ends).
`MustRead.html` is their license (SPDX `APAFML`); it must stay with the AFM files.

printpdf contains no font files of the standard fonts. `scripts/gen_base14_metrics.py` reads the
AFM files and writes the advance widths and font-wide values to `src/font/base14/afm.rs`, which
names the files it was made from and repeats the license. The test
`font::base14::tests::widths_match_the_afm_files` reads the AFM files again and checks the
generated tables.

## foxit-fonts

TrueType fonts for the 14 standard fonts, which printpdf embeds in PDF/A and PDF/X files when
the feature `include_base_fonts` is on. They are made from the Foxit fonts of PDFium, which
PDFium and pdf.js draw the standard fonts with. `LICENSE` is their license (BSD-3-Clause).

`scripts/gen_base14_fonts.py` makes them from the files that pdf.js ships (pdfjs-dist 3.0.279,
`web/standard_fonts`; the script checks their SHA-256): it keeps the glyphs of the one-byte codes
of each standard font, sets the advance widths of the AFM files (and scales an outline
horizontally where the Foxit width differs), converts the outlines from CFF to TrueType without
hints and writes the license into the `name` table. The font name is the Foxit one
(`FoxitSans-Bold` for Helvetica-Bold). The tests in `src/font/base14.rs` check the glyphs, the
`cmap` and the widths (`cargo test --features include_base_fonts`).
