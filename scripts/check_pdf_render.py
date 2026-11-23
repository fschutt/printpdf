#!/usr/bin/env python3
"""Render check of a printpdf-produced PDF for the FreeType family of viewers.

`verify_pdf_font.py` checks the Acrobat and Preview view of the file (charset
semantics). It also rejects, from the structure alone, the one encoding that cannot
satisfy both families of viewers (an sfnt-wrapped CID-keyed CFF with a non-identity
charset, #280/#281). This script covers the other family by running poppler, which
resolves codes like PDFium and Chrome (FreeType):

  1. With --forbid-otto-cid-cff, `pdffonts` must not report any font as
     "CID Type 0C (OT)" (poppler's name for a CID-keyed CFF that is still inside an
     OpenType wrapper). This is a second check for #280: fontTools and poppler must
     agree that the wrapper is gone. Pass the flag only for PDFs whose fonts are all
     CID-keyed; a name-keyed CFF is embedded as a whole sfnt and gets the same label.
  2. `pdftoppm` renders page 1 and the count of dark pixels must reach --min-ink.
     With the #280 inversion, codes were rendered as glyph indices: most CIDs were
     larger than the glyph count of the subset and the page was near-blank (about
     7400 dark px when correct, near 0 when broken, at -r 100). Glyphs that are wrong
     but inked are caught by the structural check; the minimum ink catches blank
     pages and missing glyphs, whatever the cause.

Exit code != 0 on any failure. Requires poppler-utils.
"""
import argparse
import subprocess
import sys


def pdffonts_forbid_otto_cid_cff(pdf):
    proc = subprocess.run(['pdffonts', pdf], capture_output=True, text=True)
    out = proc.stdout
    print(out.rstrip())
    if proc.returncode != 0:
        print(f'FAIL: {pdf}: pdffonts exited {proc.returncode}: {proc.stderr.strip()}')
        return False
    if 'CID Type 0C (OT)' in out:
        print(f'FAIL: {pdf}: poppler still sees a CID-keyed CFF inside an '
              f'OpenType wrapper ("CID Type 0C (OT)").')
        print('  FreeType does not flag such a face CID-keyed, so poppler and '
              'PDFium resolve Identity-H codes as glyph indices while '
              'Acrobat resolves them through the charset (#280).')
        print('  Embed the bare CFF table (/FontFile3 /Subtype /CIDFontType0C) instead.')
        return False
    return True


def dark_pixels(pdf, dpi):
    """Dark-pixel count of page 1, rendered by poppler at `dpi` in grayscale."""
    proc = subprocess.run(
        ['pdftoppm', '-gray', '-r', str(dpi), '-f', '1', '-l', '1', '-singlefile', pdf],
        capture_output=True,
    )
    pgm = proc.stdout
    # A PDF that poppler cannot render at all fails the minimum ink check.
    if proc.returncode != 0 or not pgm.startswith(b'P5'):
        print(f'pdftoppm exited {proc.returncode} for {pdf}: {proc.stderr.decode(errors="replace").strip()}')
        return 0
    # P5: "P5" <ws> width <ws> height <ws> maxval <single ws> raster
    tokens, pos = [], 2
    while len(tokens) < 3:
        while pgm[pos:pos + 1].isspace():
            pos += 1
        if pgm[pos:pos + 1] == b'#':  # comment line
            pos = pgm.index(b'\n', pos) + 1
            continue
        start = pos
        while not pgm[pos:pos + 1].isspace():
            pos += 1
        tokens.append(int(pgm[start:pos]))
    width, height, maxval = tokens
    raster = pgm[pos + 1:pos + 1 + width * height]
    threshold = maxval // 2
    return sum(1 for b in raster if b < threshold)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('pdf')
    ap.add_argument('--min-ink', type=int, required=True,
                    help='minimum dark-pixel count on page 1 at --dpi')
    ap.add_argument('--dpi', type=int, default=100)
    ap.add_argument('--forbid-otto-cid-cff', action='store_true',
                    help='fail if pdffonts reports "CID Type 0C (OT)"')
    args = ap.parse_args()

    ok = True
    if args.forbid_otto_cid_cff:
        ok = pdffonts_forbid_otto_cid_cff(args.pdf)

    ink = dark_pixels(args.pdf, args.dpi)
    if ink < args.min_ink:
        print(f'FAIL: {args.pdf}: page 1 renders with {ink} dark pixels '
              f'(< {args.min_ink}) at {args.dpi} dpi: poppler draws '
              f'blanks/notdef where the text should be.')
        ok = False
    else:
        print(f'OK: {args.pdf}: {ink} dark pixels (>= {args.min_ink}) at {args.dpi} dpi')

    sys.exit(0 if ok else 1)


if __name__ == '__main__':
    main()
