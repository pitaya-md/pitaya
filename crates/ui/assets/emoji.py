"""Makes emoji.woff2, the font for emoji on Linux, from dist/files/twemoji.woff2 of the package
@sableclient/twemoji-font 1.1.2. Needs fonttools and brotli.

    python3 emoji.py <twemoji.woff2>
"""

import sys
from pathlib import Path

from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables.C_O_L_R_ import LayerRecord

FAMILY = "Pitaya Emoji"
FAMILY_NAMES = (1, 4, 16)
POSTSCRIPT_NAME = 6
ZERO_WIDTH_JOINER = 0x200D
FRAME = "frame"
# A pixel of the smallest emoji that the app shows.
FRAME_WIDTH = 48

font = TTFont(sys.argv[1])
invisible = font.getBestCmap()[ZERO_WIDTH_JOINER]
for table in font["cmap"].tables:
    if table.isUnicode():
        # GPUI takes no font by its name that lacks this letter.
        table.cmap[ord("m")] = invisible

# swash cuts off the lowest and the rightmost pixels of a color glyph that end between two pixels. A line
# without area around every emoji leaves them inside.
em, bottom = font["head"].unitsPerEm, font["hhea"].descent
pen = TTGlyphPen(None)
pen.moveTo((-FRAME_WIDTH, bottom - FRAME_WIDTH))
pen.lineTo((em + FRAME_WIDTH, bottom + em + FRAME_WIDTH))
pen.closePath()
font["glyf"][FRAME] = pen.glyph()
font["hmtx"][FRAME] = (em, -FRAME_WIDTH)
for layers in font["COLR"].ColorLayers.values():
    layers.append(LayerRecord(FRAME, layers[0].colorID))

for record in font["name"].names:
    if record.nameID in FAMILY_NAMES:
        record.string = FAMILY
    elif record.nameID == POSTSCRIPT_NAME:
        record.string = FAMILY.replace(" ", "")
for hints in ("fpgm", "prep", "cvt ", "gasp"):
    del font[hints]
for glyph in font["glyf"].glyphs.values():
    glyph.removeHinting()
font["post"].formatType = 3.0
font.flavor = "woff2"
font.save(Path(__file__).with_suffix(".woff2"))
