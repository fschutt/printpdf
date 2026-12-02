#!/usr/bin/env python3
"""Writes third_party/foxit-fonts/*.ttf, the fonts of the feature `include_base_fonts`.

printpdf has no font programs for the 14 standard fonts, only their metrics. PDF/A and PDF/X
need every font embedded, so with the feature `include_base_fonts` printpdf embeds these
fonts in place of the standard ones. They are made from the Foxit fonts of PDFium
(BSD-3-Clause), which PDFium and pdf.js draw the standard fonts with:

- glyphs: the glyph of every one-byte code that printpdf writes for the standard font
  (WinAnsiEncoding for the twelve Latin fonts, the built-in encoding for Symbol and
  ZapfDingbats), and `.notdef`
- cmap: the character of each code in WinAnsiEncoding, as for the metrics faces of
  src/font/base14.rs (so `a` is the glyph `alpha` in the Symbol font)
- advance widths: the widths of Adobe's AFM files in third_party/adobe-core14-afm. Where the
  Foxit glyph is wider or narrower, its outline is scaled horizontally to the AFM width.
- outlines: converted from CFF to TrueType curves, without hints. TrueType can be embedded
  in PDF 1.4 (PDF/A-1); a CFF-based OpenType font cannot.

The input is the directory of the Foxit fonts as pdf.js ships them (pdfjs-dist 3.0.279,
`web/standard_fonts`; the same files are in the pdf.js repository at
`external/standard_fonts`). The files end in `.pfb` but are bare CFF fonts. The hashes in
SOURCES check that the input is the same.

Needs fontTools (pip install fonttools). The output is checked in:

    python3 scripts/gen_base14_fonts.py path/to/standard_fonts

The tests in src/font/base14.rs (with --features include_base_fonts) check the glyphs, the
cmap and the widths against the metrics.
"""

import hashlib
import importlib.util
import io
import math
import sys
import unicodedata
from pathlib import Path

from fontTools.cffLib import CFFFontSet
from fontTools.fontBuilder import FontBuilder
from fontTools.misc.timeTools import timestampFromString
from fontTools.pens.boundsPen import ControlBoundsPen
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen

ROOT = Path(__file__).resolve().parent.parent
AFM_DIR = ROOT / "third_party" / "adobe-core14-afm"
OUT_DIR = ROOT / "third_party" / "foxit-fonts"

# Importing the metrics script would write scripts/__pycache__, which cargo packages.
sys.dont_write_bytecode = True
_spec = importlib.util.spec_from_file_location(
    "gen_base14_metrics", Path(__file__).resolve().parent / "gen_base14_metrics.py"
)
metrics = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(metrics)

# The standard font, the Foxit font that replaces it, its family and its style.
FONTS = [
    ("Times-Roman", "FoxitSerif", "Foxit Serif", "Regular"),
    ("Times-Bold", "FoxitSerifBold", "Foxit Serif", "Bold"),
    ("Times-Italic", "FoxitSerifItalic", "Foxit Serif", "Italic"),
    ("Times-BoldItalic", "FoxitSerifBoldItalic", "Foxit Serif", "Bold Italic"),
    ("Helvetica", "FoxitSans", "Foxit Sans", "Regular"),
    ("Helvetica-Bold", "FoxitSansBold", "Foxit Sans", "Bold"),
    ("Helvetica-Oblique", "FoxitSansItalic", "Foxit Sans", "Italic"),
    ("Helvetica-BoldOblique", "FoxitSansBoldItalic", "Foxit Sans", "Bold Italic"),
    ("Courier", "FoxitFixed", "Foxit Fixed", "Regular"),
    ("Courier-Oblique", "FoxitFixedItalic", "Foxit Fixed", "Italic"),
    ("Courier-Bold", "FoxitFixedBold", "Foxit Fixed", "Bold"),
    ("Courier-BoldOblique", "FoxitFixedBoldItalic", "Foxit Fixed", "Bold Italic"),
    ("Symbol", "FoxitSymbol", "Foxit Symbol", "Regular"),
    ("ZapfDingbats", "FoxitDingbats", "Foxit Dingbats", "Regular"),
]

# SHA-256 of the input files (pdfjs-dist 3.0.279, web/standard_fonts).
SOURCES = {
    "FoxitSerif": "4f57d2b9d884af8f907bf22df6019b52d86cbf6214fdbd02b1ae05472a543f35",
    "FoxitSerifBold": "0bdf4b04e964139818d51eda03d566ba999fc3ba2421b1c6c51f9dc969022e80",
    "FoxitSerifItalic": "610ae0687198045c4db5d1a6650fd5e92536631706382eb8b72e38df578d0ae9",
    "FoxitSerifBoldItalic": "a406cac82583bf98175cb62c87ed5e95c45fbb34eece63a10b0a13e793cb2e10",
    "FoxitSans": "a02339e95d20db14cbdfc1c6baf359cd36a091d5434925c3a4040f60e1a1af9e",
    "FoxitSansBold": "7bdfa36de1d5757dcfaf8b8a4be95c6e41c40fa70dbed9d78bf979a7b9959054",
    "FoxitSansItalic": "7751cbefeda351708dae8c4a88db043411bc39ab2ae2097685da845d4d16f307",
    "FoxitSansBoldItalic": "555ce45924338e2e4b32821910221ce85da691fd59a9723c4c971a7c5627fc8b",
    "FoxitFixed": "b6c8fe53f134b8b6d4578cd2d544df4cee9624c4efa8d51a560fb40ea296101b",
    "FoxitFixedBold": "f1b7159702973f54fc86254ea38bcf3712b2a736eb3a0995751e9f4bb45ad603",
    "FoxitFixedItalic": "5007faf8320fa1fcc08b8894b356ad976f60b992ba29ee5272578bbdebaf3876",
    "FoxitFixedBoldItalic": "8a000945843bd31add06aee63bf9fd41b7578b4f3242a4b7cd46349ad9d24d4d",
    "FoxitSymbol": "47967d055530e7357088a08403115425643ec2cdfd6201ba8af0fbd7116c1539",
    "FoxitDingbats": "845c752392b6c914fb989c75a08b7792b88f542d2499042ef2889f8c814a16ed",
}

# The regular face of each family: its bounding box sets the line height of the family, as
# for the metrics faces (`regular_of_family` in src/font/base14.rs).
REGULAR = {
    "Times": "Times-Roman",
    "Helvetica": "Helvetica",
    "Courier": "Courier",
    "Symbol": "Symbol",
    "ZapfDingbats": "ZapfDingbats",
}
# `MIN_LINE_HEIGHT` of src/font/base14.rs.
MIN_LINE_HEIGHT = 1150

COPYRIGHT = "Copyright 2014 PDFium Authors. All rights reserved."
# A fixed date, so that the output is the same every time.
TIMESTAMP = timestampFromString("Tue Dec 01 00:00:00 2026")


def win_ansi_char(code):
    """The character of a WinAnsiEncoding code, None where the encoding has none."""
    try:
        c = bytes([code]).decode("cp1252")
    except UnicodeDecodeError:
        return None
    return None if unicodedata.category(c) == "Cc" else c


def read_cff(path):
    data = path.read_bytes()
    cff = CFFFontSet()
    cff.decompile(io.BytesIO(data), None)
    return cff[cff.fontNames[0]]


def truetype_glyph(charstring, scale_x):
    """The outline of a CFF glyph as a TrueType glyph, scaled horizontally by `scale_x`."""
    tt_pen = TTGlyphPen(None)
    pen = TransformPen(Cu2QuPen(tt_pen, max_err=1.0, reverse_direction=True), (scale_x, 0, 0, 1, 0, 0))
    charstring.draw(pen)
    return tt_pen.glyph()


def control_bounds(charstring):
    pen = ControlBoundsPen(None)
    charstring.draw(pen)
    return pen.bounds


def build(std, foxit, family, style, source_dir, license_text):
    header, _, afm_glyphs = metrics.parse_afm(AFM_DIR / f"{std}.afm")
    widths, missing = metrics.widths_by_code(std, afm_glyphs)
    assert missing == [], (std, missing)
    symbolic = std in metrics.SYMBOLIC
    name_of_code = {code: name for code, _, name in afm_glyphs if code >= 0} if symbolic else metrics.WIN_ANSI

    source = source_dir / f"{foxit}.pfb"
    digest = hashlib.sha256(source.read_bytes()).hexdigest()
    if SOURCES[foxit] != digest:
        sys.exit(f"{source}: not the file this script was written for (sha256 {digest})")
    top = read_cff(source)
    charstrings = top.CharStrings

    # Glyph order: .notdef, then the glyphs of the codes in code order (a glyph that two codes
    # select, such as `space` for 0x20 and 0xA0, once).
    order = [".notdef"]
    advance = {}
    cmap = {}
    for code in range(256):
        if widths[code] == 0:
            continue
        name = name_of_code[code]
        assert name in charstrings, (foxit, name)
        if name not in advance:
            order.append(name)
            advance[name] = widths[code]
        assert advance[name] == widths[code], (std, name)
        c = win_ansi_char(code)
        if c is not None:
            cmap[ord(c)] = name

    glyphs = {}
    scaled = []
    for name in order:
        charstring = charstrings[name]
        charstring.decompile()
        control_bounds(charstring)  # sets charstring.width
        source_width = charstring.width
        target = advance.get(name, source_width)
        scale_x = 1.0
        if name in advance and source_width > 0 and abs(source_width - target) > 0.5:
            scale_x = target / source_width
            scaled.append(f"{name} {source_width}->{target}")
        glyphs[name] = truetype_glyph(charstring, scale_x)
        advance[name] = target

    bold = "Bold" in style
    italic = "Italic" in style
    italic_angle = float(header["ItalicAngle"])
    bbox = [int(v) for v in header["FontBBox"].split()]
    regular = REGULAR[header["FamilyName"]]
    regular_header, _, _ = metrics.parse_afm(AFM_DIR / f"{regular}.afm")
    _, family_y_min, _, family_y_max = [int(v) for v in regular_header["FontBBox"].split()]
    line_gap = max(0, MIN_LINE_HEIGHT - (family_y_max - family_y_min))
    if italic_angle == 0.0:
        caret_rise, caret_run = 1, 0
    else:
        caret_rise, caret_run = 1000, round(-math.tan(math.radians(italic_angle)) * 1000)

    ps_family = family.replace(" ", "")
    ps_name = ps_family if style == "Regular" else f"{ps_family}-{style.replace(' ', '')}"

    fb = FontBuilder(1000, isTTF=True)
    fb.font.recalcTimestamp = False
    fb.setupGlyphOrder(order)
    fb.setupCharacterMap(cmap)
    fb.setupGlyf(glyphs)
    glyf = fb.font["glyf"]
    hmtx = {}
    for name in order:
        glyph = glyf[name]
        glyph.recalcBounds(glyf)
        hmtx[name] = (advance[name], getattr(glyph, "xMin", 0))
    fb.setupHorizontalMetrics(hmtx)
    fb.setupHorizontalHeader(
        ascent=family_y_max,
        descent=family_y_min,
        lineGap=line_gap,
        caretSlopeRise=caret_rise,
        caretSlopeRun=caret_run,
    )
    fb.setupNameTable(
        {
            "copyright": COPYRIGHT,
            "familyName": family,
            "styleName": style,
            "uniqueFontIdentifier": f"printpdf: {ps_name} for {std}",
            "fullName": f"{family} {style}" if style != "Regular" else family,
            "version": "Version 1.000",
            "psName": ps_name,
            "description": (
                f"{foxit} of PDFium, cut down by printpdf (scripts/gen_base14_fonts.py) to the "
                f"glyphs that the one-byte codes of the standard PDF font {std} select, with the "
                f"advance widths of Adobe's {std}.afm; outlines converted to TrueType, without "
                f"hints, and scaled horizontally where the widths differ. printpdf embeds it in "
                f"place of {std}."
            ),
            "licenseDescription": license_text,
        },
        mac=False,
    )
    fs_selection = 0
    if italic:
        fs_selection |= 1 << 0
    if bold:
        fs_selection |= 1 << 5
    if not (bold or italic):
        fs_selection |= 1 << 6
    fs_selection |= 1 << 7  # USE_TYPO_METRICS
    fb.setupOS2(
        version=4,
        usWeightClass=700 if bold else 400,
        fsType=0,
        achVendID="NONE",
        fsSelection=fs_selection,
        sTypoAscender=family_y_max,
        sTypoDescender=family_y_min,
        sTypoLineGap=line_gap,
        usWinAscent=max(family_y_max, bbox[3]),
        usWinDescent=max(-family_y_min, -bbox[1]),
        sxHeight=int(header.get("XHeight", 0)),
        sCapHeight=int(header.get("CapHeight", 0)),
        ulCodePageRange1=(1 << 31) if symbolic else (1 << 0),
        ulCodePageRange2=0,
    )
    fb.setupPost(
        keepGlyphNames=True,
        italicAngle=italic_angle,
        underlinePosition=int(header["UnderlinePosition"]),
        underlineThickness=int(header["UnderlineThickness"]),
        isFixedPitch=1 if header["IsFixedPitch"] == "true" else 0,
    )
    fb.setupMaxp()
    mac_style = (1 if bold else 0) | (2 if italic else 0)
    fb.updateHead(created=TIMESTAMP, modified=TIMESTAMP, macStyle=mac_style, fontRevision=1.0)
    out = OUT_DIR / f"{foxit}.ttf"
    fb.save(str(out))
    print(f"{out.relative_to(ROOT)}: {len(order)} glyphs, {out.stat().st_size} bytes, sha256 {digest[:16]}")
    for line in scaled:
        print(f"    scaled {line}")


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    source_dir = Path(sys.argv[1])
    license_text = (source_dir / "LICENSE_FOXIT").read_text(encoding="utf-8")
    license_text = "\n".join(line[3:] if line.startswith("// ") else line.lstrip("/") for line in license_text.splitlines()).strip()
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    (OUT_DIR / "LICENSE").write_text(license_text + "\n", encoding="utf-8")
    for std, foxit, family, style in FONTS:
        build(std, foxit, family, style, source_dir, license_text)


if __name__ == "__main__":
    main()
