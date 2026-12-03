#!/usr/bin/env python3
"""Writes the metrics of the 14 standard PDF fonts and the fonts of the feature `include_base_fonts`.

A PDF only names a standard font (`/BaseFont /Helvetica`) and the viewer draws the text. printpdf
still needs the metrics of these fonts to measure text, and PDF/A and PDF/X need every font
embedded, so with the feature `include_base_fonts` printpdf embeds fonts in place of the standard
ones. Both are made from the Foxit fonts of PDFium (BSD-3-Clause), which PDFium and pdf.js draw
the standard fonts with. No other font data is used. The script writes:

- src/font/base14/metrics.rs: the advance width of the glyph that each one-byte code selects
  (WinAnsiEncoding for the twelve Latin fonts, the built-in encoding for Symbol and
  ZapfDingbats) and the font-wide values of each font
- third_party/foxit-fonts/*.ttf, the fonts of `include_base_fonts`, and LICENSE, the license of
  the Foxit fonts. Each font has:
  - glyphs: the glyph of every one-byte code that printpdf writes for the standard font, and
    `.notdef`
  - cmap: the character of each code in WinAnsiEncoding, as for the metrics faces of
    src/font/base14.rs (so `a` is the glyph `alpha` in the Symbol font)
  - advance widths: those of the Foxit glyphs, the same numbers as in metrics.rs
  - outlines: converted from CFF to TrueType curves, without hints. TrueType can be embedded in
    PDF 1.4 (PDF/A-1); a CFF-based OpenType font cannot.

The widths are the native widths of the Foxit glyphs, and the outlines are not scaled. The widths
equal those of Adobe's Core 14 AFM files, the usual metrics of the standard fonts, except for 16
of the 3,007 codes (ADOBE_DIFFERENCES). They were compared once with the AFM files, which printpdf
does not contain.

The code to glyph name tables are the standard encodings (ISO 32000-1, Annex D): WinAnsiEncoding
for the Latin fonts, and for Symbol and ZapfDingbats the encodings of D.5 and D.6. The Foxit files
do not carry them (their CFF encoding is the default). The tables of Symbol and ZapfDingbats were
compared once with the AFM files and with the encodings of pdf.js, and all three agree, except that
D.6 lacks 14 codes of ZapfDingbats (ZAPF_RUNS).

The font-wide values come from the Foxit fonts as well:

- FontBBox is the union of the bounds of all glyphs. The FontBBox in the CFF header is not that
  (FoxitSerif says -250 to 878 vertically, its glyphs reach from -218 to 898).
- ItalicAngle, UnderlinePosition and UnderlineThickness are the values of the CFF header, except
  for the italic angle of the two italic Foxit Fixed fonts (ITALIC_ANGLE).
- IsFixedPitch is true when all widths are equal. The CFF header says false for Foxit Fixed.
- The cap height and the x height (OS/2 of the TrueType fonts) are the tops of `H` and `x`.

The input is the directory of the Foxit fonts as pdf.js ships them, with their license
(pdfjs-dist 3.0.279: https://cdn.jsdelivr.net/npm/pdfjs-dist@3.0.279/standard_fonts/FoxitSans.pfb
and so on, and LICENSE_FOXIT; the same files are in the pdf.js repository at
`external/standard_fonts`). The files end in `.pfb` but are bare CFF fonts. The hashes in SOURCES
check that the input is the same.

Needs fontTools (pip install fonttools). The output is checked in, and a second run writes the
same bytes:

    python3 -I scripts/gen_base14_fonts.py path/to/standard_fonts

The tests in src/font/base14.rs read the fonts and check the tables (with --features
include_base_fonts they also check the glyphs and the cmap).
"""

import hashlib
import io
import math
import re
import sys
import textwrap
import unicodedata
from dataclasses import dataclass
from pathlib import Path

from fontTools.agl import toUnicode
from fontTools.cffLib import CFFFontSet
from fontTools.fontBuilder import FontBuilder
from fontTools.misc.timeTools import timestampFromString
from fontTools.pens.boundsPen import BoundsPen
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.ttGlyphPen import TTGlyphPen

ROOT = Path(__file__).resolve().parent.parent
OUT_DIR = ROOT / "third_party" / "foxit-fonts"
OUT_METRICS = ROOT / "src" / "font" / "base14" / "metrics.rs"

# The standard font, the Foxit font that replaces it, its family and its style. In the order of
# `BuiltinFont` (`BuiltinFont::get_num`).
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

# SHA-256 of the input files (pdfjs-dist 3.0.279, standard_fonts).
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

SYMBOLIC = {"Symbol", "ZapfDingbats"}

# The regular face of each family: its bounding box sets the line height of the family, as for
# the metrics faces (`regular_of_family` in src/font/base14.rs).
REGULAR = {
    "Times": "Times-Roman",
    "Helvetica": "Helvetica",
    "Courier": "Courier",
    "Symbol": "Symbol",
    "ZapfDingbats": "ZapfDingbats",
}
# `MIN_LINE_HEIGHT` of src/font/base14.rs.
MIN_LINE_HEIGHT = 1150

# The Foxit files say the italic angle is 0 for the two italic faces of Foxit Fixed, but their
# stems lean by 11 to 12 degrees. -12 is the usual angle of an oblique Courier.
ITALIC_ANGLE = {"FoxitFixedItalic": -12.0, "FoxitFixedBoldItalic": -12.0}

# The codes whose Foxit width is not the width in Adobe's Core 14 AFM files, found by comparing
# the two once: (standard font, glyph, Foxit width, Adobe width). The other 2,991 of the 3,007
# codes have the same width. The script checks the Foxit widths.
ADOBE_DIFFERENCES = [
    ("Times-Roman", "Euro", 722, 500),
    ("Times-Bold", "Euro", 722, 500),
    ("Times-BoldItalic", "Euro", 667, 500),
    ("Helvetica", "Euro", 667, 556),
    ("Helvetica", "guilsinglright", 366, 333),
    ("Helvetica", "guillemotleft", 612, 556),
    ("Helvetica", "guillemotright", 612, 556),
    ("Helvetica-Bold", "at", 1072, 975),
    ("Helvetica-Bold", "Euro", 722, 556),
    ("Helvetica-Oblique", "at", 1116, 1015),
    ("Helvetica-Oblique", "Euro", 667, 556),
    ("Helvetica-Oblique", "guilsinglleft", 350, 333),
    ("Helvetica-BoldOblique", "five", 528, 556),
    ("Helvetica-BoldOblique", "at", 1072, 975),
    ("Helvetica-BoldOblique", "Euro", 722, 556),
    ("Helvetica-BoldOblique", "oslash", 519, 611),
]

COPYRIGHT = "Copyright 2014 PDFium Authors. All rights reserved."
# A fixed date, so that the output is the same every time.
TIMESTAMP = timestampFromString("Tue Dec 01 00:00:00 2026")

# The glyph name of each WinAnsiEncoding code (ISO 32000-1, Annex D.2). Codes the encoding
# leaves undefined are missing. 0xA0 is the glyph `space` and 0xAD the glyph `hyphen`.
WIN_ANSI = {}
ASCII = (
    "space exclam quotedbl numbersign dollar percent ampersand quotesingle parenleft "
    "parenright asterisk plus comma hyphen period slash zero one two three four five six "
    "seven eight nine colon semicolon less equal greater question at A B C D E F G H I J K L "
    "M N O P Q R S T U V W X Y Z bracketleft backslash bracketright asciicircum underscore "
    "grave a b c d e f g h i j k l m n o p q r s t u v w x y z braceleft bar braceright "
    "asciitilde"
).split()
assert len(ASCII) == 0x7F - 0x20
for i, name in enumerate(ASCII):
    WIN_ANSI[0x20 + i] = name
WIN_ANSI.update(
    {
        0x80: "Euro",
        0x82: "quotesinglbase",
        0x83: "florin",
        0x84: "quotedblbase",
        0x85: "ellipsis",
        0x86: "dagger",
        0x87: "daggerdbl",
        0x88: "circumflex",
        0x89: "perthousand",
        0x8A: "Scaron",
        0x8B: "guilsinglleft",
        0x8C: "OE",
        0x8E: "Zcaron",
        0x91: "quoteleft",
        0x92: "quoteright",
        0x93: "quotedblleft",
        0x94: "quotedblright",
        0x95: "bullet",
        0x96: "endash",
        0x97: "emdash",
        0x98: "tilde",
        0x99: "trademark",
        0x9A: "scaron",
        0x9B: "guilsinglright",
        0x9C: "oe",
        0x9E: "zcaron",
        0x9F: "Ydieresis",
    }
)
LATIN1 = (
    "space exclamdown cent sterling currency yen brokenbar section dieresis copyright "
    "ordfeminine guillemotleft logicalnot hyphen registered macron degree plusminus "
    "twosuperior threesuperior acute mu paragraph periodcentered cedilla onesuperior "
    "ordmasculine guillemotright onequarter onehalf threequarters questiondown Agrave Aacute "
    "Acircumflex Atilde Adieresis Aring AE Ccedilla Egrave Eacute Ecircumflex Edieresis "
    "Igrave Iacute Icircumflex Idieresis Eth Ntilde Ograve Oacute Ocircumflex Otilde "
    "Odieresis multiply Oslash Ugrave Uacute Ucircumflex Udieresis Yacute Thorn germandbls "
    "agrave aacute acircumflex atilde adieresis aring ae ccedilla egrave eacute ecircumflex "
    "edieresis igrave iacute icircumflex idieresis eth ntilde ograve oacute ocircumflex "
    "otilde odieresis divide oslash ugrave uacute ucircumflex udieresis yacute thorn "
    "ydieresis"
).split()
assert len(LATIN1) == 0x100 - 0xA0
for i, name in enumerate(LATIN1):
    WIN_ANSI[0xA0 + i] = name
# The code of each glyph, the codes 0xA0 and 0xAD left out (the codes of `space` and `hyphen`
# are 0x20 and 0x2D).
WIN_ANSI_CODE = {name: code for code, name in WIN_ANSI.items() if code not in (0xA0, 0xAD)}

# The glyph name of each code of the built-in encodings of Symbol (ISO 32000-1, Annex D.5, 189
# codes) and ZapfDingbats (D.6), as runs of consecutive codes: (first code, names). The table of
# D.6 has 188 of the 202 codes of the font: it leaves out 0x80 to 0x8D (the glyphs a85 to a96,
# a205 and a206), which the font has and which pdf.js lists too.
SYMBOL_RUNS = [
    (
        0x20,
        "space exclam universal numbersign existential percent ampersand suchthat parenleft "
        "parenright asteriskmath plus comma minus period slash zero one two three four five six "
        "seven eight nine colon semicolon less equal greater question congruent Alpha Beta Chi "
        "Delta Epsilon Phi Gamma Eta Iota theta1 Kappa Lambda Mu Nu Omicron Pi Theta Rho Sigma "
        "Tau Upsilon sigma1 Omega Xi Psi Zeta bracketleft therefore bracketright perpendicular "
        "underscore radicalex alpha beta chi delta epsilon phi gamma eta iota phi1 kappa lambda "
        "mu nu omicron pi theta rho sigma tau upsilon omega1 omega xi psi zeta braceleft bar "
        "braceright similar",
    ),
    (
        0xA0,
        "Euro Upsilon1 minute lessequal fraction infinity florin club diamond heart spade "
        "arrowboth arrowleft arrowup arrowright arrowdown degree plusminus second greaterequal "
        "multiply proportional partialdiff bullet divide notequal equivalence approxequal "
        "ellipsis arrowvertex arrowhorizex carriagereturn aleph Ifraktur Rfraktur weierstrass "
        "circlemultiply circleplus emptyset intersection union propersuperset reflexsuperset "
        "notsubset propersubset reflexsubset element notelement angle gradient registerserif "
        "copyrightserif trademarkserif product radical dotmath logicalnot logicaland logicalor "
        "arrowdblboth arrowdblleft arrowdblup arrowdblright arrowdbldown lozenge angleleft "
        "registersans copyrightsans trademarksans summation parenlefttp parenleftex parenleftbt "
        "bracketlefttp bracketleftex bracketleftbt bracelefttp braceleftmid braceleftbt braceex",
    ),
    (
        0xF1,
        "angleright integral integraltp integralex integralbt parenrighttp parenrightex "
        "parenrightbt bracketrighttp bracketrightex bracketrightbt bracerighttp bracerightmid "
        "bracerightbt",
    ),
]
ZAPF_RUNS = [
    (
        0x20,
        "space a1 a2 a202 a3 a4 a5 a119 a118 a117 a11 a12 a13 a14 a15 a16 a105 a17 a18 a19 a20 "
        "a21 a22 a23 a24 a25 a26 a27 a28 a6 a7 a8 a9 a10 a29 a30 a31 a32 a33 a34 a35 a36 a37 a38 "
        "a39 a40 a41 a42 a43 a44 a45 a46 a47 a48 a49 a50 a51 a52 a53 a54 a55 a56 a57 a58 a59 a60 "
        "a61 a62 a63 a64 a65 a66 a67 a68 a69 a70 a71 a72 a73 a74 a203 a75 a204 a76 a77 a78 a79 "
        "a81 a82 a83 a84 a97 a98 a99 a100",
    ),
    (0x80, "a89 a90 a93 a94 a91 a92 a205 a85 a206 a86 a87 a88 a95 a96"),
    (
        0xA1,
        "a101 a102 a103 a104 a106 a107 a108 a112 a111 a110 a109 a120 a121 a122 a123 a124 a125 "
        "a126 a127 a128 a129 a130 a131 a132 a133 a134 a135 a136 a137 a138 a139 a140 a141 a142 "
        "a143 a144 a145 a146 a147 a148 a149 a150 a151 a152 a153 a154 a155 a156 a157 a158 a159 "
        "a160 a161 a163 a164 a196 a165 a192 a166 a167 a168 a169 a170 a171 a172 a173 a162 a174 "
        "a175 a176 a177 a178 a179 a193 a180 a199 a181 a200 a182",
    ),
    (
        0xF1,
        "a201 a183 a184 a197 a185 a194 a198 a186 a195 a187 a188 a189 a190 a191",
    ),
]


def runs_to_codes(runs):
    codes = {}
    for first, names in runs:
        for i, name in enumerate(names.split()):
            assert first + i not in codes
            codes[first + i] = name
    return codes


SYMBOL = runs_to_codes(SYMBOL_RUNS)
ZAPF = runs_to_codes(ZAPF_RUNS)
assert len(SYMBOL) == 189 and len(ZAPF) == 202


def win_ansi_char(code):
    """The character of a WinAnsiEncoding code, None where the encoding has none."""
    try:
        c = bytes([code]).decode("cp1252")
    except UnicodeDecodeError:
        return None
    return None if unicodedata.category(c) == "Cc" else c


def check_win_ansi():
    """The glyph name of each code stands for its character (by the Adobe Glyph List)."""
    codes = {code for code in range(256) if win_ansi_char(code) is not None}
    assert codes == set(WIN_ANSI), sorted(codes ^ set(WIN_ANSI))
    for code, name in WIN_ANSI.items():
        if code == 0xA0:
            assert name == "space"
        elif code == 0xAD:
            assert name == "hyphen"
        else:
            assert toUnicode(name) == win_ansi_char(code), (code, name)


def names_of_codes(std):
    """The glyph name of each one-byte code that printpdf writes for the standard font."""
    if std == "Symbol":
        return SYMBOL
    if std == "ZapfDingbats":
        return ZAPF
    return WIN_ANSI


def family_of(std):
    """`Times` for `Times-BoldItalic`."""
    return std.split("-")[0]


def full_name_of(std):
    """`Times Bold Italic` for `Times-BoldItalic`."""
    return re.sub(r"(?<=[a-z])(?=[A-Z])", " ", std.replace("-", " "))


def read_cff(path):
    data = path.read_bytes()
    cff = CFFFontSet()
    cff.decompile(io.BytesIO(data), None)
    return cff[cff.fontNames[0]]


def measure_glyph(charstring):
    """The advance width of a CFF glyph and the bounds of its outline (None for no outline)."""
    charstring.decompile()
    pen = BoundsPen(None)
    charstring.draw(pen)  # sets charstring.width
    width = charstring.width
    assert width == int(width), width
    return int(width), pen.bounds


def truetype_glyph(charstring):
    """The outline of a CFF glyph as a TrueType glyph."""
    tt_pen = TTGlyphPen(None)
    charstring.draw(Cu2QuPen(tt_pen, max_err=1.0, reverse_direction=True))
    return tt_pen.glyph()


@dataclass
class Face:
    """What is measured from one Foxit font."""

    std: str
    foxit: str
    family: str
    style: str
    digest: str
    top: object
    names: dict  # the glyph name of each code
    widths: list  # the advance width of each code, 0 where the code selects no glyph
    bbox: list  # x min, y min, x max, y max of all glyphs
    italic_angle: float
    is_fixed_pitch: bool
    cap_height: int
    x_height: int


def measure(std, foxit, family, style, source_dir):
    source = source_dir / f"{foxit}.pfb"
    digest = hashlib.sha256(source.read_bytes()).hexdigest()
    if SOURCES[foxit] != digest:
        sys.exit(f"{source}: not the file this script was written for (sha256 {digest})")
    top = read_cff(source)
    charstrings = top.CharStrings

    names = names_of_codes(std)
    widths = [0] * 256
    for code, name in names.items():
        assert name in charstrings, (foxit, code, name)
        width, _ = measure_glyph(charstrings[name])
        assert width > 0, (foxit, name)
        widths[code] = width
    # WinAnsiEncoding draws the glyphs `space` and `hyphen` for 0xA0 and 0xAD.
    if std not in SYMBOLIC:
        assert widths[0xA0] == widths[0x20] and widths[0xAD] == widths[0x2D], std

    x_min = y_min = math.inf
    x_max = y_max = -math.inf
    tops = {}
    for name in charstrings.keys():
        _, bounds = measure_glyph(charstrings[name])
        tops[name] = bounds[3] if bounds else 0
        if name == ".notdef" or bounds is None:
            continue
        x_min, y_min = min(x_min, bounds[0]), min(y_min, bounds[1])
        x_max, y_max = max(x_max, bounds[2]), max(y_max, bounds[3])
    bbox = [x_min, y_min, x_max, y_max]
    assert all(v == int(v) for v in bbox), bbox
    bbox = [int(v) for v in bbox]

    italic = "Italic" in style
    italic_angle = float(ITALIC_ANGLE.get(foxit, top.ItalicAngle))
    assert (italic_angle != 0.0) == italic, (foxit, italic_angle)
    assert top.UnderlinePosition < 0 < top.UnderlineThickness, foxit
    is_fixed_pitch = len({w for w in widths if w}) == 1
    assert is_fixed_pitch == std.startswith("Courier"), std

    return Face(
        std=std,
        foxit=foxit,
        family=family,
        style=style,
        digest=digest,
        top=top,
        names=names,
        widths=widths,
        bbox=bbox,
        italic_angle=italic_angle,
        is_fixed_pitch=is_fixed_pitch,
        cap_height=int(tops.get("H", 0)),
        x_height=int(tops.get("x", 0)),
    )


def check_adobe_differences(faces):
    """The recorded differences are the Foxit widths of the input."""
    for std, glyph, foxit_width, adobe_width in ADOBE_DIFFERENCES:
        face = faces[std]
        codes = [code for code, name in face.names.items() if name == glyph]
        assert len(codes) == 1, (std, glyph)
        assert face.widths[codes[0]] == foxit_width != adobe_width, (std, glyph)


def adobe_difference_lines():
    """One line per glyph: its code, and its Foxit and Adobe widths in the fonts that differ."""
    lines = []
    glyphs = sorted({glyph for _, glyph, _, _ in ADOBE_DIFFERENCES}, key=lambda g: WIN_ANSI_CODE[g])
    for glyph in glyphs:
        by_widths = {}
        for std, g, foxit_width, adobe_width in ADOBE_DIFFERENCES:
            if g == glyph:
                by_widths.setdefault((foxit_width, adobe_width), []).append(std)
        parts = []
        for (foxit_width, adobe_width), fonts in by_widths.items():
            parts.append(f"{foxit_width} instead of {adobe_width} in {' and '.join(fonts)}")
        lines.append(f"{glyph} (code {WIN_ANSI_CODE[glyph]:#04x}): " + ", ".join(parts))
    return lines



def family_extent(face, faces):
    """The top and bottom of the bounding box of the regular face of the family of `face`."""
    regular = faces[REGULAR[family_of(face.std)]]
    return regular.bbox[3], regular.bbox[1]


def build_font(face, faces, license_text):
    top = face.top
    charstrings = top.CharStrings
    symbolic = face.std in SYMBOLIC

    # Glyph order: .notdef, then the glyphs of the codes in code order (a glyph that two codes
    # select, such as `space` for 0x20 and 0xA0, once).
    order = [".notdef"]
    advance = {}
    cmap = {}
    for code in range(256):
        if face.widths[code] == 0:
            continue
        name = face.names[code]
        if name not in advance:
            order.append(name)
            advance[name] = face.widths[code]
        assert advance[name] == face.widths[code], (face.std, name)
        c = win_ansi_char(code)
        if c is not None:
            cmap[ord(c)] = name

    glyphs = {}
    for name in order:
        width, _ = measure_glyph(charstrings[name])
        if name in advance:
            assert width == advance[name], (face.std, name)
        advance[name] = width
        glyphs[name] = truetype_glyph(charstrings[name])

    bold = "Bold" in face.style
    italic = "Italic" in face.style
    family_y_max, family_y_min = family_extent(face, faces)
    line_gap = max(0, MIN_LINE_HEIGHT - (family_y_max - family_y_min))
    if face.italic_angle == 0.0:
        caret_rise, caret_run = 1, 0
    else:
        caret_rise, caret_run = 1000, round(-math.tan(math.radians(face.italic_angle)) * 1000)

    ps_family = face.family.replace(" ", "")
    ps_name = ps_family if face.style == "Regular" else f"{ps_family}-{face.style.replace(' ', '')}"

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
            "familyName": face.family,
            "styleName": face.style,
            "uniqueFontIdentifier": f"printpdf: {ps_name} for {face.std}",
            "fullName": f"{face.family} {face.style}" if face.style != "Regular" else face.family,
            "version": "Version 1.000",
            "psName": ps_name,
            "description": (
                f"{face.foxit} of PDFium, cut down by printpdf (scripts/gen_base14_fonts.py) to the "
                f"glyphs that the one-byte codes of the standard PDF font {face.std} select, with "
                f"the advance widths of the Foxit glyphs; outlines converted to TrueType, without "
                f"hints. printpdf embeds it in place of {face.std}."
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
        usWinAscent=max(family_y_max, face.bbox[3]),
        usWinDescent=max(-family_y_min, -face.bbox[1]),
        sxHeight=face.x_height,
        sCapHeight=face.cap_height,
        ulCodePageRange1=(1 << 31) if symbolic else (1 << 0),
        ulCodePageRange2=0,
    )
    fb.setupPost(
        keepGlyphNames=True,
        italicAngle=face.italic_angle,
        underlinePosition=int(top.UnderlinePosition),
        underlineThickness=int(top.UnderlineThickness),
        isFixedPitch=1 if face.is_fixed_pitch else 0,
    )
    fb.setupMaxp()
    mac_style = (1 if bold else 0) | (2 if italic else 0)
    fb.updateHead(created=TIMESTAMP, modified=TIMESTAMP, macStyle=mac_style, fontRevision=1.0)
    out = OUT_DIR / f"{face.foxit}.ttf"
    fb.save(str(out))
    print(f"{out.relative_to(ROOT)}: {len(order)} glyphs, {out.stat().st_size} bytes, sha256 {face.digest[:16]}")


def rust_str(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def metrics_module(faces):
    out = []
    out.append("//! The metrics of the 14 standard PDF fonts.")
    out.append("//!")
    out.append("//! Generated by scripts/gen_base14_fonts.py. Do not edit by hand.")
    out.append("//!")
    header = (
        "They are measured from the Foxit fonts of PDFium (BSD-3-Clause, the license is in "
        "third_party/foxit-fonts/LICENSE) in the files that pdf.js ships (pdfjs-dist 3.0.279, "
        "standard_fonts). Each table has the font-wide values and the advance width of the glyph "
        "that each one-byte code selects: the codes of WinAnsiEncoding for the twelve Latin fonts "
        "(that is how printpdf writes their text) and the codes of the built-in encoding for "
        "Symbol and ZapfDingbats. Kerning pairs, glyph bounding boxes and ligatures are left out. "
        "The fonts that the feature `include_base_fonts` embeds have the same widths."
    )
    for line in textwrap.wrap(header, width=96):
        out.append("//! " + line)
    out.append("//!")
    adobe = (
        "The widths are the widths of the Foxit glyphs. They equal the widths in Adobe's Core 14 "
        "AFM files, the usual metrics of the standard fonts, except for "
        f"{len(ADOBE_DIFFERENCES)} of the 3,007 codes:"
    )
    for line in textwrap.wrap(adobe, width=96):
        out.append("//! " + line)
    out.append("//!")
    for text in adobe_difference_lines():
        wrapped = textwrap.wrap(text, width=94)
        out.append("//! - " + wrapped[0])
        for line in wrapped[1:]:
            out.append("//!   " + line)
    out.append("")
    out.append("use super::Metrics;")
    out.append("")
    for std, foxit, _, _ in FONTS:
        face = faces[std]
        top = face.top
        out.append(f"/// {std}, measured from {foxit}.")
        out.append(f"pub(super) static {std.upper().replace('-', '_')}: Metrics = Metrics {{")
        out.append(f"    font_name: {rust_str(std)},")
        out.append(f"    full_name: {rust_str(full_name_of(std))},")
        out.append(f"    family_name: {rust_str(family_of(std))},")
        out.append(f"    version: {rust_str(top.version)},")
        out.append(f"    notice: {rust_str(COPYRIGHT)},")
        out.append(f"    italic_angle: {face.italic_angle!r},")
        out.append(f"    is_fixed_pitch: {'true' if face.is_fixed_pitch else 'false'},")
        out.append(f"    font_bbox: [{', '.join(str(v) for v in face.bbox)}],")
        out.append(f"    underline_position: {int(top.UnderlinePosition)},")
        out.append(f"    underline_thickness: {int(top.UnderlineThickness)},")
        out.append("    widths: [")
        for row in range(0, 256, 16):
            values = ", ".join(str(w) for w in face.widths[row : row + 16])
            out.append(f"        {values}, // {row:#04x}")
        out.append("    ],")
        out.append("};")
        out.append("")
    while out and out[-1] == "":
        out.pop()
    return "\n".join(out) + "\n"


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    source_dir = Path(sys.argv[1])
    license_text = (source_dir / "LICENSE_FOXIT").read_text(encoding="utf-8")
    license_text = "\n".join(
        line[3:] if line.startswith("// ") else line.lstrip("/") for line in license_text.splitlines()
    ).strip()

    check_win_ansi()
    faces = {std: measure(std, foxit, family, style, source_dir) for std, foxit, family, style in FONTS}
    check_adobe_differences(faces)

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    (OUT_DIR / "LICENSE").write_text(license_text + "\n", encoding="utf-8")
    for std, _, _, _ in FONTS:
        build_font(faces[std], faces, license_text)

    OUT_METRICS.parent.mkdir(parents=True, exist_ok=True)
    OUT_METRICS.write_text(metrics_module(faces), encoding="utf-8")
    print(f"{OUT_METRICS.relative_to(ROOT)}: {len(FONTS)} fonts, {OUT_METRICS.stat().st_size} bytes")
    print(f"{len(ADOBE_DIFFERENCES)} of the 3,007 codes differ from Adobe's widths (ADOBE_DIFFERENCES)")


if __name__ == "__main__":
    main()
