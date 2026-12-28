#!/usr/bin/env python3
"""Rewrites the old name in the public pages: names.py <file>... Prose gets Taloplex; commands, paths and links get
taloplex; Left alone: `OTTOSPACE_*`, `~/.ottospace` and `crates/ottospace*` (see docs/ai/taloplex/rename.md)."""
import re, sys
KEEP = re.compile(r'ottospace\.(?:app|sock)\b|dev\.ottospace|ottospace_repo|&quot;ottospace(?: light)?&quot;|"ottospace(?: light)?"|skills/ottospace|ottospace-aarch64[\w.-]*|~/\.ottospace\b|(?:<checkout>|<repo>)?/?\.ottospace/|crates/ottospace[\w-]*|ottospace-(?:core|mac|agents|link|sessions|routines|remote|worker|moves)[\w-]*')
CODE = re.compile(r'```.*?```|`[^`\n]*`|<(?:code|pre)\b.*?</(?:code|pre)>|https?://[^\s)"\'<>]+|(?:href|src|id|content)="(?:https?:|#)[^"]*"', re.S)
def low(s): return s.replace('ottospace', 'taloplex')
def cap(s): return s.replace('ottospace', 'Taloplex')
def outside(rx, s, a, b):
    out, i = [], 0
    for m in rx.finditer(s): out += [b(s[i:m.start()]), a(m[0])]; i = m.end()
    return ''.join(out + [b(s[i:])])
def convert(s): return outside(CODE, s, lambda c: outside(KEEP, c, str, low), lambda p: outside(KEEP, p, str, cap))
if __name__ == '__main__':
    for f in sys.argv[1:]:
        s = open(f).read(); t = convert(s)
        if t != s: open(f, 'w').write(t)
        print(f, s.count('ottospace') + s.count('OTTOSPACE'), '->', t.count('ottospace') + t.count('OTTOSPACE'))
