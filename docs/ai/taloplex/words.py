#!/usr/bin/env python3
"""Renames the product in what people read, `ottospace` to `Taloplex`: the text in Rust string literals (tests too)
the agent guide's and the reference's prose. Commands, paths, identifiers and comments stay. Safe to run again: words.py"""
import re, subprocess
def files(*p): return subprocess.run(['git', 'ls-files', *p], capture_output=True, text=True, check=True).stdout.split()
LIT = re.compile(r'//[^\n]*|/\*.*?\*/|r(?P<h>#*)"(?P<raw>.*?)"(?P=h)|"(?P<s>(?:[^"\\]|\\.)*)"|\'(?:[^\'\\]|\\.)\'', re.S)
CMD = r'(?: (?:ctl|skill|mcp|edit|remote|rescue|freeze|sessions|city-replay|speech-helper|guard|typing-echo|light|\[|\{version|\d+\.\d))'
WORD = re.compile(r"""(?<![/.\-:=@$"~])(?:(?<!\w)|(?<=\\n))(?<!build: )(?<!name: )ottospace(?![\w/\-@"]|\.\w|::|://|\\"|""" + CMD + ')')
def prose(t):
    if t.strip() == 'ottospace': return t
    return ''.join(p if i % 2 else re.sub(r'\b([Aa])n Taloplex', r'\1 Taloplex', WORD.sub('Taloplex', p)) for i, p in enumerate(re.split(r'(``.+?``|`[^`]*`)', t, flags=re.S)))
def lit(m):
    k = 'raw' if m['raw'] is not None else 's'
    if m[k] is None: return m[0]
    a, b = m.start(k) - m.start(), m.end(k) - m.start()
    return m[0][:a] + prose(m[0][a:b]) + m[0][b:]
# Where the word is a made-up repository's, or a path said aloud.
NOT = ('/goto.rs', '/spoken.rs')
# Its `///` lines are the settings' help.
HELP = 'src/settings.rs'
n = 0
for f in files('crates/*.rs'):
    if f.endswith(NOT): continue
    s = open(f).read(); t = LIT.sub(lit, s)
    if f.endswith(HELP): t = re.sub(r'^ *///.*', lambda m: prose(m[0]), t, flags=re.M)
    if t != s: n += 1; open(f, 'w').write(t)
for f in files('crates/ottospace/skill/*.md', 'docs/reference.md', 'docs/cheat-sheet.md', 'docs/ai/agent-runners.md'):
    s = open(f).read(); t = ''.join(p if i % 2 else prose(p) for i, p in enumerate(re.split(r'(```.*?```|\n\s*\n)', s, flags=re.S)))
    if t != s: n += 1; open(f, 'w').write(t)
print(n, 'files')
