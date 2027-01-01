#!/usr/bin/env python3
"""Draws the name logo: word.svg, word-light.svg, and lockup.svg with the icon. The letters are drawn here, no font."""
import math, pathlib
OUT = pathlib.Path(__file__).parent
T, B, M = 34, 100, 67  # centre lines: top of the small letters, baseline, middle bar

def glyphs(w, s, c, soft, slit):
    """Each letter: (width, stroked path, filled path). w: width, s: stroke, c: corner cut, soft: round it, slit: gap or 0."""
    h, end = s / 2, B + s / 2
    def k(x, y, X, Y, cx, cy):  # a corner from x,y to X,Y about cx,cy: a cut, or a tight curve
        q = .72
        return f'L{x} {y}' + (f'C{x+(cx-x)*q:g} {y+(cy-y)*q:g} {X+(cx-X)*q:g} {Y+(cy-Y)*q:g} {X} {Y}' if soft else f'L{X} {Y}')
    tr, br = k(w-c, T, w, T+c, w, T), k(w, B-c, w-c, B, w, B)
    bl, tl = k(c, B, 0, B-c, 0, B), k(0, T+c, c, T, 0, T)
    t = f'M14 8' + k(14, B-c, 14+c, B, 14, B) + f'H{w*.72:g}' + (f'M{14+h+slit} {T}H{w*.72:g}' if slit else f'M0 {T}H{w*.72:g}')
    a = f'M{w*.1:g} {T}' + tr + f'V{end}' + f'M{w-h-slit if slit else w} {B}' + bl + k(0, M+c*.7, c*.7, M, 0, M) + f'H{w-h-slit if slit else w}'
    o = f'M{c} {T}' + tr + br + bl + tl + 'Z'
    if slit: o = f'M0 {M-slit/2}' + tl + tr + f'V{M-slit/2}M{w} {M+slit/2}' + br + bl + f'V{M+slit/2}'  # the visor's slit
    p = f'M0 134V{T}' + tr + br + (f'H{h+slit}' if slit else 'H0')
    e = (f'M{h+slit} {M}H{w+h}' if slit else f'M0 {M}H{w}') + (f'M{w} {M+h}' if slit else f'M{w} {M+h}') + k(w, T+c, w-c, T, w, T) + k(c, T, 0, T+c, 0, T) + k(0, B-c, c, B, 0, B) + f'H{w*.94:g}'
    y0, y1, W = T-h, B+h, w+s*.7
    b = s * math.hypot(W-s*1.2, y1-y0) / (y1-y0)  # a diagonal's width along the baseline
    X = lambda *q: 'M' + 'L'.join(f'{x-h*.7:g} {y:g}' for x, y in q) + 'Z'
    if slit:
        g = slit*.55; m = W/2
        x = X((0,y0),(b,y0),(m-g+b/2-s*.2,M),(b,y1),(0,y1),(m-g-b/2-s*.2,M)) + X((W,y0),(W-b,y0),(m+g-b/2+s*.2,M),(W-b,y1),(W,y1),(m+g+b/2+s*.2,M))
    else: x = X((0,y0),(b,y0),(W,y1),(W-b,y1)) + X((b,y1),(0,y1),(W-b,y0),(W,y0))
    return {'t': (w*.72, t, ''), 'a': (w, a, ''), 'l': (0, f'M0 0V{end}', ''), 'o': (w, o, ''), 'p': (w, p, ''), 'e': (w, e, ''), 'x': (w, '', x)}

def word(w, s, c, soft=False, slit=0, gap=16, vowels=0):
    g, x, out = glyphs(w, s, c, soft, slit), s/2, []
    if vowels: g |= {v: q for v, q in glyphs(w, s, c, soft, vowels).items() if v in 'aoe'}  # only these are cut
    for i, ch in enumerate('taloplex'):
        gw, st, fi = g[ch]
        out.append(f'<path transform="translate({x:g} 0)" d="{st or fi}" ' + (f'stroke="@{i//4}" stroke-width="{s}" stroke-miterlimit="8"/>' if st else f'fill="@{i//4}"/>'))
        x += gw + s + gap
    return x - gap - s/2, ''.join(out)
def svg(spec, pair):
    w, body = word(**spec)
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="-4 -4 {w+8:g} 142" fill="none">{body.replace("@0", pair[0]).replace("@1", pair[1])}</svg>'

SPEC = dict(w=62, s=16, c=16, vowels=7)
DARK, LIGHT = ('#ffcf8a', '#ff4f98'), ('#b8641a', '#d81f74')  # talo, plex: on a dark and on a light background

if __name__ == '__main__':
    (OUT/'word.svg').write_text(svg(SPEC, DARK)); (OUT/'word-light.svg').write_text(svg(SPEC, LIGHT))
    w, body = word(**SPEC)
    icon = (OUT/'../../../crates/ottospace/assets/icon.svg').read_text().replace('<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024"', '<svg x="20" y="20" width="360" height="360" viewBox="100 100 824 824"')
    (OUT/'lockup.svg').write_text(f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {440+w*1.7+60:.0f} 400" fill="none"><rect width="100%" height="100%" fill="#07050f"/>{icon}<g transform="translate(430 98) scale(1.7)">{body.replace("@0", DARK[0]).replace("@1", DARK[1])}</g></svg>''')
