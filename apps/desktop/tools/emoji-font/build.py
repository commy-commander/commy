import itertools
import sys
from functools import partial
from multiprocessing import Pool
from pathlib import Path

import pathops
from fontTools.colorLib.builder import ColorPaletteType, buildCOLR, buildCPAL
from fontTools.feaLib.builder import addOpenTypeFeaturesFromString
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.cu2quPen import Cu2QuPen
from fontTools.pens.transformPen import TransformPen
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.svgLib.path import parse_path
from fontTools.ttLib import newTable
from fontTools.ttLib.tables._c_m_a_p import CmapSubtable
from picosvg.svg import SVG

FAMILY = "Commy Emoji"
UPEM = 1024
DRAWN_SIDE = 1200
ADVANCE = 1275
ASCENT = 950
DESCENT = -250
KEYCAP_BASE_GAP = 60
WHITE = (255, 255, 255, 255)
RIM_COLOUR = (201, 205, 246, 255)
RIM_WIDTH = 28
FLAG_EDGE = "flag edge"
FLAG_EDGE_ON_DARK = (201, 204, 216, 0)
FLAG_EDGE_ON_LIGHT = (201, 204, 216, 255)
DARK_LUMINANCE = 0.07
MOSTLY = 0.5
NAMED_COLOURS = {"black": "#000000", "white": "#ffffff", "red": "#ff0000", "green": "#008000", "navy": "#000080"}
CURVE_ERROR = 1.0

VARIATION_SELECTOR = 0xFE0F
JOINER = 0x200D
KEYCAP = 0x20E3
KEYCAP_BASES = [ord(c) for c in "0123456789#*"]
TAGS = [*range(0xE0030, 0xE003A), *range(0xE0061, 0xE007B), 0xE007F]
SKIN_TONES = set(range(0x1F3FB, 0x1F400))
REGIONAL_LETTERS = range(0x1F1E6, 0x1F200)
WHITE_FLAG, BLACK_FLAG = 0x1F3F3, 0x1F3F4
INVISIBLE = [VARIATION_SELECTOR, JOINER, KEYCAP, *TAGS]
SIDE_GAP = (ADVANCE - DRAWN_SIDE) / 2
BUILD_DATE = 3850000000


def glyph_name(points):
    return "u" + "_".join(f"{p:X}" for p in points)


def colour_of(shape):
    value = shape.fill.strip().lower()
    digits = NAMED_COLOURS.get(value, value)[1:]
    if len(digits) == 3:
        digits = "".join(c * 2 for c in digits)
    if len(digits) != 6:
        raise ValueError(f"unsupported fill {shape.fill}")
    rgb = tuple(int(digits[i:i + 2], 16) for i in (0, 2, 4))
    return (*rgb, round(255 * shape.opacity * shape.fill_opacity))


def centred_in_font_units(box):
    scale = DRAWN_SIDE / max(box.w, box.h)
    left = SIDE_GAP + (DRAWN_SIDE - box.w * scale) / 2 - box.x * scale
    top = ASCENT - (DRAWN_SIDE - box.h * scale) / 2 + box.y * scale
    return (scale, 0, 0, -scale, left, top)


def outline(path, placement):
    glyph = TTGlyphPen(None)
    curves = Cu2QuPen(glyph, max_err=CURVE_ERROR, reverse_direction=True)
    parse_path(path, TransformPen(curves, placement))
    return glyph.glyph()


def luminance(colour):
    linear = [c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in (v / 255 for v in colour[:3])]
    return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]


def region(shape):
    path = pathops.Path()
    shape.draw(path.getPen(glyphSet=None), None)
    path.simplify(fix_winding=True)
    return path


def grown(covered):
    edge = pathops.Path(covered)
    edge.stroke(2 * RIM_WIDTH, pathops.LineCap.ROUND_CAP, pathops.LineJoin.ROUND_JOIN, 4)
    edge.convertConicsToQuads()
    pen = TTGlyphPen(None)
    pathops.op(covered, edge, pathops.PathOp.UNION).draw(Cu2QuPen(pen, max_err=CURVE_ERROR, reverse_direction=False))
    return pen.glyph()


def rim_for_dark_art(layers):
    solid = [(luminance(colour) < DARK_LUMINANCE, shape) for colour, shape in layers if colour[3] == 255 and shape.numberOfContours]
    if not any(dark for dark, _ in solid):
        return []
    covered, dark_area = pathops.Path(), 0
    for dark, shape in reversed(solid):
        whole = region(shape)
        if dark:
            dark_area += pathops.op(whole, covered, pathops.PathOp.DIFFERENCE).area
        covered = pathops.op(covered, whole, pathops.PathOp.UNION)
    if dark_area < MOSTLY * covered.area:
        return []
    return [(RIM_COLOUR, grown(covered))]


def edge_for_flag(layers):
    covered = pathops.Path()
    for _, shape in layers:
        if shape.numberOfContours:
            covered = pathops.op(covered, region(shape), pathops.PathOp.UNION)
    return [(FLAG_EDGE, grown(covered))]


def extent_marks(layers):
    boxes = [shape.coordinates.calcBounds() for _, shape in layers if shape.numberOfContours]
    pen = TTGlyphPen(None)
    for corner in ((min(b[0] for b in boxes), min(b[1] for b in boxes)), (max(b[2] for b in boxes), max(b[3] for b in boxes))):
        pen.moveTo(corner)
        pen.endPath()
    return pen.glyph()


def keycap_base(layers):
    pen = TTGlyphPen(None)
    white = [shape for colour, shape in layers if colour == WHITE]
    left = min(min(x for x, _ in shape.coordinates) for shape in white)
    right = max(max(x for x, _ in shape.coordinates) for shape in white)
    bottom = min(min(y for _, y in shape.coordinates) for shape in white)
    for shape in white:
        shape.draw(TransformPen(pen, (1, 0, 0, 1, KEYCAP_BASE_GAP - left, -bottom)), None)
    return pen.glyph(), right - left + 2 * KEYCAP_BASE_GAP


def code_points(source):
    return tuple(int(p, 16) for p in source.stem.split("-"))


def people_bases(sequences):
    return {points[0] for points in sequences if SKIN_TONES.intersection(points)}


def is_flag(points):
    return points[0] == WHITE_FLAG or (len(points) > 1 and (points[0] in REGIONAL_LETTERS or points[0] == BLACK_FLAG))


def surround(points, layers, people):
    if is_flag(points):
        return edge_for_flag(layers)
    return [] if points[0] in people else rim_for_dark_art(layers)


def draw(people, source):
    svg = SVG.parse(str(source))
    placement = centred_in_font_units(svg.view_box())
    layers = []
    for shape in svg.topicosvg().shapes():
        path = shape.as_path().d
        if path:
            layers.append((colour_of(shape), outline(path, placement)))
    points = code_points(source)
    return points, surround(points, layers, people) + layers


def spellings(points):
    bare = [p for p in points if p != VARIATION_SELECTOR]
    if bare[-1] == KEYCAP:
        return [[bare[0], KEYCAP], [bare[0], VARIATION_SELECTOR, KEYCAP]]
    if TAGS[-1] in bare or bare[0] in REGIONAL_LETTERS:
        return [bare]
    parts = [[]]
    for p in bare:
        if p == JOINER:
            parts.append([])
        else:
            parts[-1].append(p)
    optional = [[part, part + [VARIATION_SELECTOR]] if len(part) == 1 else [part] for part in parts]
    joined = []
    for choice in itertools.product(*optional):
        sequence = list(choice[0])
        for part in choice[1:]:
            sequence += [JOINER, *part]
        joined.append(sequence)
    return joined


def ligature_rules(sequences):
    rules = {}
    for points in sequences:
        for spelling in spellings(points):
            rules[tuple(spelling)] = glyph_name(points)
    ordered = sorted(rules.items(), key=lambda rule: (-len(rule[0]), rule[0]))
    lines = [f"  sub {' '.join(glyph_name([p]) for p in spelling)} by {target};" for spelling, target in ordered if len(spelling) > 1]
    body = "\n".join(lines)
    return f"languagesystem DFLT dflt;\nlanguagesystem latn dflt;\nfeature ccmp {{\n  lookup sequences useExtension {{\n{body}\n  }} sequences;\n}} ccmp;\n"


def variation_table(singles):
    table = CmapSubtable.newSubtable(14)
    table.platformID, table.platEncID, table.language = 0, 5, 0
    table.cmap = {}
    table.uvsDict = {VARIATION_SELECTOR: [(p, None) for p in singles]}
    return table


def shades(palette, flag_edge):
    return [tuple(channel / 255 for channel in (flag_edge if colour == FLAG_EDGE else colour)) for colour in palette]


def build(artwork, version):
    sources = sorted(Path(artwork).glob("*.svg"))
    people = people_bases(map(code_points, sources))
    with Pool() as pool:
        drawn = dict(pool.imap_unordered(partial(draw, people), sources, chunksize=8))
    singles = sorted(points[0] for points in drawn if len(points) == 1)
    sequences = sorted(points for points in drawn if len(points) > 1)

    empty = TTGlyphPen(None).glyph()
    glyphs = {".notdef": empty}
    advances = {".notdef": ADVANCE}
    cmap = {}
    for p in INVISIBLE:
        glyphs[glyph_name([p])] = empty
        advances[glyph_name([p])] = 0
        cmap[p] = glyph_name([p])
    for p in KEYCAP_BASES:
        glyphs[glyph_name([p])], advances[glyph_name([p])] = keycap_base(drawn[(p, KEYCAP)])
        cmap[p] = glyph_name([p])

    palette, layer_names, colour_layers = {}, {}, {}
    for points in [*((p,) for p in singles), *sequences]:
        name = glyph_name(points)
        glyphs[name] = extent_marks(drawn[points])
        advances[name] = ADVANCE
        if len(points) == 1:
            cmap[points[0]] = name
        layers = []
        for colour, shape in drawn[points]:
            key = (tuple(map(tuple, shape.coordinates)), bytes(shape.flags), tuple(shape.endPtsOfContours)) if shape.numberOfContours else None
            if key is None:
                continue
            if key not in layer_names:
                layer_names[key] = f"l{len(layer_names)}"
                glyphs[layer_names[key]] = shape
                advances[layer_names[key]] = ADVANCE
            layers.append((layer_names[key], palette.setdefault(colour, len(palette))))
        colour_layers[name] = layers

    font = FontBuilder(UPEM, isTTF=True)
    font.setupGlyphOrder(list(glyphs))
    font.setupCharacterMap(cmap)
    font.setupGlyf(glyphs)
    table = font.font["glyf"]
    font.setupHorizontalMetrics({name: (advances[name], getattr(table[name], "xMin", 0)) for name in glyphs})
    font.setupHorizontalHeader(ascent=ASCENT, descent=DESCENT)
    font.setupNameTable({
        "copyright": "Emoji artwork by Twemoji and its contributors, CC-BY 4.0. Turned into a font for Commy.",
        "familyName": FAMILY,
        "styleName": "Regular",
        "uniqueFontIdentifier": f"{FAMILY} {version}",
        "fullName": FAMILY,
        "version": f"Version {version}",
        "psName": "CommyEmoji-Regular",
        "licenseDescription": "Creative Commons Attribution 4.0 International",
        "licenseInfoURL": "https://creativecommons.org/licenses/by/4.0/",
    })
    font.setupOS2(sTypoAscender=ASCENT, sTypoDescender=DESCENT, sTypoLineGap=0, usWinAscent=ASCENT, usWinDescent=-DESCENT)
    font.setupPost(keepGlyphNames=False)
    ttf = font.font
    ttf["cmap"].tables.append(variation_table(singles))
    ttf["COLR"] = buildCOLR(colour_layers, version=0)
    ttf["CPAL"] = buildCPAL(
        [shades(palette, FLAG_EDGE_ON_DARK), shades(palette, FLAG_EDGE_ON_LIGHT)],
        [ColorPaletteType.USABLE_WITH_DARK_BACKGROUND, ColorPaletteType.USABLE_WITH_LIGHT_BACKGROUND],
    )
    ttf["head"].created = ttf["head"].modified = BUILD_DATE
    ttf.recalcTimestamp = False
    addOpenTypeFeaturesFromString(ttf, ligature_rules(sequences))
    return ttf, len(drawn)


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit("usage: python build.py <twemoji checkout> <twemoji version> <output folder>")
    checkout, version, out = sys.argv[1:]
    font, count = build(Path(checkout) / "assets" / "svg", version)
    folder = Path(out)
    folder.mkdir(parents=True, exist_ok=True)
    font.save(folder / "commy-emoji.ttf")
    font.flavor = "woff2"
    font.save(folder / "commy-emoji.woff2")
    print(f"{count} emoji from Twemoji {version} written to {folder}")
