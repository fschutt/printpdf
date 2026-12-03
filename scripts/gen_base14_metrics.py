#!/usr/bin/env python3
"""Writes src/font/base14/afm.rs, the metrics of the 14 standard PDF fonts.

Reads Adobe's Core 14 AFM files in third_party/adobe-core14-afm/ and keeps the font-wide
values and the advance width of every glyph that a one-byte code selects: the codes of
WinAnsiEncoding for the twelve Latin fonts (that is how printpdf writes their text) and the
codes of the built-in encoding for Symbol and ZapfDingbats. Kerning pairs, glyph bounding
boxes and ligatures are left out.

The output is checked in. Run this again only if the AFM files or the format change:

    python3 scripts/gen_base14_metrics.py

The test `font::base14::tests::widths_match_the_afm_files` reads the AFM files again and
checks the generated tables against printpdf's own WinAnsi table.
"""

from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
AFM_DIR = ROOT / "third_party" / "adobe-core14-afm"
OUT = ROOT / "src" / "font" / "base14" / "afm.rs"

# In the order of `BuiltinFont` (`BuiltinFont::get_num`).
FONTS = [
    "Times-Roman",
    "Times-Bold",
    "Times-Italic",
    "Times-BoldItalic",
    "Helvetica",
    "Helvetica-Bold",
    "Helvetica-Oblique",
    "Helvetica-BoldOblique",
    "Courier",
    "Courier-Oblique",
    "Courier-Bold",
    "Courier-BoldOblique",
    "Symbol",
    "ZapfDingbats",
]

SYMBOLIC = {"Symbol", "ZapfDingbats"}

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


def parse_afm(path):
    """The header values (key to the rest of the line) and the glyphs (code, width, name)."""
    header = {}
    comments = []
    glyphs = []
    in_metrics = False
    for line in path.read_bytes().decode("latin-1").splitlines():
        line = line.strip()
        if not line:
            continue
        if in_metrics:
            if line.startswith("EndCharMetrics"):
                in_metrics = False
                continue
            fields = {}
            for part in line.split(";"):
                part = part.strip()
                if not part:
                    continue
                key, _, value = part.partition(" ")
                fields.setdefault(key, value.strip())
            glyphs.append((int(fields["C"]), int(fields["WX"]), fields["N"]))
            continue
        if line.startswith("StartCharMetrics"):
            in_metrics = True
            continue
        if line.startswith("StartKernData"):
            break
        key, _, value = line.partition(" ")
        if key == "Comment":
            comments.append(value.strip())
        else:
            header.setdefault(key, value.strip())
    return header, comments, glyphs


def widths_by_code(name, glyphs):
    """The width of each one-byte code, 0 where the code selects no glyph."""
    widths = [0] * 256
    if name in SYMBOLIC:
        for code, width, _ in glyphs:
            if code >= 0:
                assert widths[code] == 0, (name, code)
                assert width > 0, (name, code)
                widths[code] = width
        return widths, []
    by_name = {}
    for _, width, glyph in glyphs:
        by_name[glyph] = width
    missing = []
    for code, glyph in WIN_ANSI.items():
        if glyph in by_name:
            assert by_name[glyph] > 0, (name, glyph)
            widths[code] = by_name[glyph]
        else:
            missing.append(f"{code:#04x} {glyph}")
    return widths, missing


def rust_str(s):
    return '"' + s.replace("\\", "\\\\").replace('"', '\\"') + '"'


def main():
    license_html = (AFM_DIR / "MustRead.html").read_text(encoding="latin-1")
    start = license_html.index("This file and the 14")
    end = license_html.index("support the use of the AFM files.") + len(
        "support the use of the AFM files."
    )
    license_paragraph = license_html[start:end]

    out = []
    out.append("// Generated by scripts/gen_base14_metrics.py from Adobe's Core 14 AFM files in")
    out.append("// third_party/adobe-core14-afm/. Do not edit by hand.")
    out.append("//")
    out.append("// Modified from the AFM files: only the font-wide values and the advance widths are kept. The")
    out.append("// widths are listed by the one-byte code that printpdf writes (WinAnsiEncoding for the Latin")
    out.append("// fonts, the built-in encoding for Symbol and ZapfDingbats) instead of by glyph. Kerning pairs,")
    out.append("// glyph bounding boxes and ligatures are left out.")
    out.append("//")
    out.append("// The license of the AFM files, from third_party/adobe-core14-afm/MustRead.html:")
    out.append("//")
    out.append("// " + license_paragraph)
    out.append("")
    out.append("use super::Afm;")
    out.append("")
    for name in FONTS:
        header, comments, glyphs = parse_afm(AFM_DIR / f"{name}.afm")
        assert header["FontName"] == name, name
        widths, missing = widths_by_code(name, glyphs)
        # Every glyph of WinAnsiEncoding is in the Latin AFM files (the Euro as an unencoded entry).
        assert missing == [], (name, missing)
        bbox = [int(v) for v in header["FontBBox"].split()]
        out.append(f"/// {name}.afm")
        out.append("///")
        out.append("/// " + header["Notice"])
        for comment in comments:
            if comment.startswith("Copyright"):
                out.append("/// " + comment)
        out.append(f"pub(super) static {name.upper().replace('-', '_')}: Afm = Afm {{")
        out.append(f"    font_name: {rust_str(header['FontName'])},")
        out.append(f"    full_name: {rust_str(header['FullName'])},")
        out.append(f"    family_name: {rust_str(header['FamilyName'])},")
        out.append(f"    version: {rust_str(header['Version'])},")
        out.append(f"    notice: {rust_str(header['Notice'])},")
        out.append(f"    italic_angle: {float(header['ItalicAngle'])!r},")
        out.append(f"    is_fixed_pitch: {header['IsFixedPitch']},")
        out.append(f"    font_bbox: [{', '.join(str(v) for v in bbox)}],")
        out.append(f"    underline_position: {int(header['UnderlinePosition'])},")
        out.append(f"    underline_thickness: {int(header['UnderlineThickness'])},")
        out.append("    widths: [")
        for row in range(0, 256, 16):
            values = ", ".join(str(w) for w in widths[row : row + 16])
            out.append(f"        {values}, // {row:#04x}")
        out.append("    ],")
        out.append("};")
        out.append("")
    while out and out[-1] == "":
        out.pop()
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text("\n".join(out) + "\n", encoding="utf-8")
    print(f"wrote {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
