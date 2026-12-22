"""Cut the headline fonts down to the letters Ember draws.

Run in a directory with the fonts installed; it writes the .ttf files there:

    npm install @fontsource/red-hat-display @fontsource/alexandria
    pip install fonttools brotli uharfbuzz
    python subset.py

Arabic glyphs are also mapped to their presentation forms, which is what
src/tui/bidi.rs produces, so Ember needs no text shaper of its own.
"""

import unicodedata

import uharfbuzz as hb
from fontTools import subset
from fontTools.ttLib import TTFont

FONTS = "node_modules/@fontsource"
JOINER = "\u200d"


def unpack(source, target):
    """A .woff2 as a plain .ttf."""
    font = TTFont(source)
    font.flavor = None
    font.save(target)


def slim(font, target, codepoints):
    """Save `font` with only `codepoints`, and nothing a rasteriser ignores."""
    options = subset.Options()
    options.layout_features = []
    options.hinting = False
    options.name_IDs = [0, 1, 2, 13, 14]
    options.notdef_outline = True
    options.glyph_names = False
    options.drop_tables += ["GSUB", "GPOS", "GDEF", "STAT", "DSIG"]
    cutter = subset.Subsetter(options)
    cutter.populate(unicodes=codepoints)
    cutter.subset(font)
    font.save(target)


def presentation_forms(path, font):
    """Which glyph the font uses for each joined form of each letter."""
    order = font.getGlyphOrder()
    shaper = hb.Font(hb.Face(open(path, "rb").read()))
    ignored = {font.getBestCmap().get(ord(JOINER)), "space", "uni200D", ".notdef"}

    def shape(text):
        buffer = hb.Buffer()
        buffer.add_str(text)
        buffer.guess_segment_properties()
        hb.shape(shaper, buffer)
        names = (order[info.codepoint] for info in buffer.glyph_infos)
        return [name for name in names if name not in ignored]

    forms = {}
    for codepoint in [*range(0xFB50, 0xFC00), *range(0xFE70, 0xFEFD)]:
        form, *letters = unicodedata.decomposition(chr(codepoint)).split() or [""]
        text = "".join(chr(int(letter, 16)) for letter in letters)
        joined = {
            "<isolated>": text,
            "<initial>": text + JOINER,
            "<medial>": JOINER + text + JOINER,
            "<final>": JOINER + text,
        }.get(form)
        if joined and len(glyphs := shape(joined)) == 1:
            forms[codepoint] = glyphs[0]
    return forms


def main():
    for part in ("latin", "latin-ext"):
        path = f"full-{part}.ttf"
        unpack(f"{FONTS}/red-hat-display/files/red-hat-display-{part}-900-normal.woff2", path)
        font = TTFont(path)
        slim(font, f"red-hat-display-{part}.ttf", list(font.getBestCmap()))

    path = "full-arabic.ttf"
    unpack(f"{FONTS}/alexandria/files/alexandria-arabic-800-normal.woff2", path)
    font = TTFont(path)
    letters = list(font.getBestCmap())
    forms = presentation_forms(path, font)
    for table in font["cmap"].tables:
        if table.isUnicode():
            table.cmap.update(forms)
    slim(font, "alexandria-arabic.ttf", letters + list(forms))


if __name__ == "__main__":
    main()
