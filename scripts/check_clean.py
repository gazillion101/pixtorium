#!/usr/bin/env python3
"""The repository is public: nothing in it may name the products it grew from
or their authors, or tell how their features were recovered. Lists each
such reference (file:line) and fails if there is one. Run by scripts/gate.sh.

The names are kept here ROT13-encoded, so this file does not carry them.
"""
import codecs
import re
import subprocess
import sys

# Words only (ROT13 turns regex escapes into other letters); a space in a
# name also matches no space.
NAMES = [codecs.decode(n, 'rot13') for n in ('cvpgher zna', 'czna', 'cbgncbi', 'fgbvx', 'cvpgherfdhr')]

PATTERNS = [(re.compile(r'\b' + n.replace(' ', ' ?') + r'\b', re.I), 'a name') for n in NAMES] + [
    (re.compile(r'decompil|disassembl|ghidra|reverse[- ]engineer', re.I), 'how it was recovered'),
    (re.compile(r'\b[A-Z0-9]{3,}32\.(DLL|dll)\b|\b[A-Z]{3,}\.EXE\b'), 'an old program file'),
    (re.compile(r'\b(1\.55|3\.0|5\.0)[ -](engine|version)\b', re.I), 'an engine version'),
    (re.compile(r'\b(as|like|in|from|than|unlike) (in )?the original\b|\bthe original\'s\b|'
                r'\bthe original (programs?|dialogs?|engines?|code|editors?|modules?|DLLs?|routines?|implementations?|loader|'
                r'executable|filters?|effects?|plug-?ins?|versions?)\b|'
                r'\bFixed( from the original)?:', re.I), 'the original'),
    (re.compile(r'\(id \d{3}\b|\bINI [A-Z][A-Za-z0-9]*\b|\bkey [A-Z][A-Z0-9_]{2,}[),]|data\[0x[0-9a-f]+\]|'
                r'\b(FUN|DAT|LAB|sub)_[0-9a-f]{4,}\b|\bseg\d{1,3}:[0-9a-f]{4}\b|help `\w+`|\bresource (id|ID)\b|'
                r'emulated[ _]dll|\bConfidence: (high|medium|low)\b'), 'a detail of the old program'),
    (re.compile(r'\bthe (1\.55|old|shipped) executable\b|\bWin(16|32) (API|MulDiv|LineDDA)|\b_ftol\b|\bx87\b|'
                r'\bGetTickCount\b|\bthe old (engines?|editor|programs?|DLLs?|code)\b|\bDLL\b|\bMS C\b|'
                r'\bthe shipped (DLLs?|INI|files?)\b|\bPMGetProfile|\bWM_COMMAND\b'), 'a detail of the old program'),
    (re.compile(r'\b(recovered|ported) from\b|\bthe ports (in|of)\b|\b[Tt]he port (clamps|writes|caps|keeps|'
                r'uses|does|reads|rounds|follows|matches|instead|forces|accepts|adds|skips)\b|\bby the port\b'),
     'how it was recovered'),
    (re.compile(r'\b(199[0-9]|200[0-9]) (dialog|version|release|engine|code|manual)\b', re.I), 'a date of the old program'),
]

# A bare old version number, in prose only (a comment or a document line):
# numbers in code are left alone.
VERSION = re.compile(r'(?<![.\d])(1\.55|3\.0|5\.0)(?![.\d])(?!\s*(device|[-+*/)\],;]))')
PROSE = re.compile(r'^\s*(//|#|\*|-|>|\w)')

# Files that may: this check itself.
SKIP = {'scripts/check_clean.py'}

# The lineage, said once (owner, 2026-10-22): a line with this phrase may
# name the predecessor, in these files only.
LINEAGE = 'is ideologically rooted in'
LINEAGE_FILES = {'src/ui/mod.rs', 'site/_src/index.html'}
# The About box's two messages, in the translations' files: the sentence
# and the link's text, with whatever each language makes of them.


def lineage_lines(f, lines):
    """Line numbers of a translations file (locales/*.po, .pot) that belong
    to the About box's lineage sentence or its link."""
    # The site's messages (W-34): the sentence is one message, in every language.
    if f.startswith('site/i18n/') and f.endswith('.json'):
        return {n for n, line in enumerate(lines, 1) if line.strip().startswith('"about.lineage"')}
    if not (f.startswith('locales/') and f.endswith(('.po', '.pot'))):
        return set()
    out, block = set(), []
    for n, line in enumerate(lines + [''], 1):
        if line.strip():
            block.append((n, line))
            continue
        text = ' '.join(l for _, l in block)
        if LINEAGE in text or 'msgid "Picture Man on GitHub"' in text:
            out.update(n for n, _ in block)
        block = []
    return out


def main():
    files = subprocess.run(['git', 'ls-files'], capture_output=True, text=True, check=True).stdout.split('\n')
    found = 0
    for f in files:
        # Licence texts and the vendored decoder are other people's words, as written.
        if not f or f in SKIP or f.startswith('vendor/rav1d/') or '/LICENSE' in f or f.startswith('LICENSE') or '/OFL-' in f or f.startswith('assets/licenses/'):
            continue
        try:
            lines = open(f, encoding='utf-8').read().split('\n')
        except (UnicodeDecodeError, IsADirectoryError, FileNotFoundError):
            continue
        prose_file = f.endswith(('.md', '.txt'))
        lineage_ok = lineage_lines(f, lines)
        for n, line in enumerate(lines, 1):
            why = next((w for p, w in PATTERNS if p.search(line)), None)
            if why == 'a name' and n in lineage_ok:
                why = None
            if why == 'a name' and f in LINEAGE_FILES and (LINEAGE in line or 'gazillion101/pictureman' in line):
                why = None
            if why is None and VERSION.search(line):
                comment = line.split('//', 1)[1] if '//' in line else None
                if (prose_file and PROSE.match(line)) or (comment and VERSION.search(comment)):
                    why = 'an old version number'
            if why:
                found += 1
                print(f'{f}:{n}: {why}: {line.strip()[:140]}')
        # A name split over two lines ("… Picture\n// Man …").
        flat = re.sub(r'\s*\n\s*(//[/!]?|#|\*)?\s*', ' ', '\n'.join(lines))
        for p, why in PATTERNS[:len(NAMES)]:
            for m in p.finditer(flat):
                if f in LINEAGE_FILES and LINEAGE in flat[max(0, m.start() - 200):m.end() + 50]:
                    continue
                if not any(p.search(line) for line in lines):
                    found += 1
                    print(f'{f}: a name, across lines: …{flat[max(0, m.start() - 40):m.end() + 10]}…')
    if found:
        print(f'{found} references to remove', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())
