#!/usr/bin/env python3
"""Build the Mac icon font, desktop/app/assets/voxa-icons-mac.ttf, from fluent-mac.tsv.

    pip install fonttools && python tools/icons/make_mac_font.py

macOS has no Segoe Fluent Icons and its licence forbids bundling it. This font carries Microsoft's
MIT licensed Fluent UI System Icons at the same code points, so home.rs draws the same I_ constants
on both. Windows never loads it. The output is the same bytes every time.
"""

from pathlib import Path

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.svgLib.path import parse_path

HERE = Path(__file__).resolve().parent
OUT = HERE.parents[1] / "desktop/app/assets/voxa-icons-mac.ttf"
VERSION = "1.1.348"  # @fluentui/svg-icons
EM = 2048
# Fluent draws inside a wider margin than Segoe: a little larger, about the centre, evens them out.
GROW = 1.08


def main() -> None:
    empty = TTGlyphPen(None).glyph()
    # GPUI on macOS skips a font with no "m" (it measures with it), so there is an empty one.
    glyphs, cmap = {".notdef": empty, "m": empty}, {ord("m"): "m"}
    for line in (HERE / "fluent-mac.tsv").read_text(encoding="utf-8").splitlines():
        if line.startswith("#"):
            continue
        cp, _segoe, name, box, path = line.split("\t")
        k = EM / float(box) * GROW
        off = EM * (1 - GROW) / 2
        pen = TTGlyphPen(None)
        # SVG's y runs down, a font's runs up.
        parse_path(path, TransformPen(Cu2QuPen(pen, 1.0), (k, 0, 0, -k, off, EM - off)))
        glyphs[name] = pen.glyph()
        cmap[int(cp, 16)] = name
    fb = FontBuilder(EM, isTTF=True)
    fb.setupGlyphOrder(list(glyphs))
    fb.setupCharacterMap(cmap)
    fb.setupGlyf(glyphs)
    glyf = fb.font["glyf"]
    fb.setupHorizontalMetrics({g: (EM, getattr(glyf[g], "xMin", 0) or 0) for g in glyphs})
    # One em tall from the baseline, like Segoe Fluent Icons, so icons centre in their line.
    fb.setupHorizontalHeader(ascent=EM, descent=0)
    fb.setupNameTable({
        "copyright": "Copyright (c) 2020 Microsoft Corporation. MIT License.",
        "familyName": "Voxa Icons", "styleName": "Regular", "uniqueFontIdentifier": f"Voxa Icons {VERSION}",
        "fullName": "Voxa Icons", "version": f"Version {VERSION}", "psName": "VoxaIcons-Regular",
    })
    fb.setupOS2(sTypoAscender=EM, sTypoDescender=0, sTypoLineGap=0, usWinAscent=EM, usWinDescent=0)
    fb.setupPost()
    fb.updateHead(created=0, modified=0)
    fb.font.recalcTimestamp = False
    fb.save(OUT)
    print(f"{OUT.name}: {len(cmap) - 1} icons, {OUT.stat().st_size} bytes")


if __name__ == "__main__":
    main()
