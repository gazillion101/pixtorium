#!/usr/bin/env python3
"""Which requirements are checked, and how (spec-assurance, phase 4).

Every requirement ID defined in docs/requirements/*.md (a "**ID" at the
start of an item) is looked up where it is cited, and given the strongest
assurance found:

  spec+oracle  cited in spec/*.agda and in src/ui/spec_conformance.rs
  spec         cited in spec/*.agda only
  e2e          cited in tests/*.rs
  unit         cited in a test module in src/ (after #[cfg(test)])
  code         cited in src/ outside the tests only
  none         cited nowhere but its own document

  python3 scripts/req_coverage.py            the summary, per document
  python3 scripts/req_coverage.py --none     also every uncited ID
  python3 scripts/req_coverage.py --check    the gate's ratchet: in the
      documents the spec covers, the uncited count may not grow past
      scripts/req_coverage_baseline.json (--update writes it)
"""
import collections
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
REQ = ROOT / 'docs' / 'requirements'
BASELINE = ROOT / 'scripts' / 'req_coverage_baseline.json'
# The documents whose rules the Agda spec states.
SPEC_DOCS = ['layers.md', 'assistant.md', 'move-tool.md', 'layer-styles.md']
DEFINED = re.compile(r'^\s*(?:[-*]\s+)?\*\*([A-Z]{1,4}-\d+[a-z]?)\b', re.M)
CITED = re.compile(r'(?<![A-Za-z0-9-])([A-Z]{1,4}-\d+[a-z]?)(?![0-9A-Za-z])')
ORDER = ['spec+oracle', 'spec', 'e2e', 'unit', 'code', 'none']


def proposed(item):
    """Whether a requirement's own text marks it PROPOSED (written for the
    owner to read before it is built: nothing can test it yet) or withdrawn
    (kept so its number is not used again: nothing to test)."""
    return re.search(r'\bPROPOSED\b|\(withdrawn\b', item) is not None


def defined():
    """ID -> the document that defines it (the first, if several); a
    PROPOSED requirement is not one yet."""
    out = {}
    for doc in sorted(REQ.glob('*.md')):
        text = doc.read_text(encoding='utf-8')
        found = list(DEFINED.finditer(text))
        for i, m in enumerate(found):
            item = text[m.start():found[i + 1].start() if i + 1 < len(found) else len(text)]
            if not proposed(item.split('\n\n')[0]):
                out.setdefault(m.group(1), doc.name)
    return out


def cited_in(paths):
    ids = set()
    for p in paths:
        ids.update(CITED.findall(p.read_text(encoding='utf-8', errors='ignore')))
    return ids


def unit_and_code():
    unit, code = set(), set()
    for p in (ROOT / 'src').rglob('*.rs'):
        text = p.read_text(encoding='utf-8', errors='ignore')
        if p.name == 'spec_conformance.rs':
            continue
        at = text.find('#[cfg(test)]')
        body, tests = (text, '') if at < 0 else (text[:at], text[at:])
        code.update(CITED.findall(body))
        unit.update(CITED.findall(tests))
    return unit, code


def assurance():
    ids = defined()
    spec = cited_in((ROOT / 'spec').glob('*.agda'))
    oracle = cited_in([ROOT / 'src' / 'ui' / 'spec_conformance.rs'])
    e2e = cited_in((ROOT / 'tests').glob('*.rs'))
    unit, code = unit_and_code()
    out = {}
    for i in ids:
        if i in spec and i in oracle:
            out[i] = 'spec+oracle'
        elif i in spec:
            out[i] = 'spec'
        elif i in e2e:
            out[i] = 'e2e'
        elif i in unit:
            out[i] = 'unit'
        elif i in code:
            out[i] = 'code'
        else:
            out[i] = 'none'
    return ids, out


def uncited_by_doc(ids, level):
    c = collections.Counter(ids[i] for i, lv in level.items() if lv == 'none')
    return {d: c.get(d, 0) for d in SPEC_DOCS}


def main(argv):
    ids, level = assurance()
    by_doc = collections.defaultdict(collections.Counter)
    for i, lv in level.items():
        by_doc[ids[i]][lv] += 1
    if '--check' in argv or '--update' in argv:
        now = uncited_by_doc(ids, level)
        if '--update' in argv:
            BASELINE.write_text(json.dumps(now, indent=1, sort_keys=True) + '\n')
            print(f'baseline written: {now}')
            return 0
        base = json.loads(BASELINE.read_text())
        worse = {d: (base.get(d, 0), n) for d, n in now.items() if n > base.get(d, 0)}
        if worse:
            for d, (b, n) in worse.items():
                new = sorted(i for i, lv in level.items() if lv == 'none' and ids[i] == d)
                print(f'{d}: {n} requirements cited nowhere, {b} before; e.g. {new[-5:]}')
            print('Cite each new requirement in the test (or spec) that checks it.')
            return 1
        print(f'requirement coverage: uncited in the spec documents {now} (baseline {base})')
        return 0
    total = collections.Counter(level.values())
    print(f'{len(ids)} requirements: ' + ', '.join(f'{lv} {total[lv]}' for lv in ORDER))
    for doc in sorted(by_doc):
        c = by_doc[doc]
        print(f'  {doc:24} ' + '  '.join(f'{lv} {c[lv]}' for lv in ORDER if c[lv]))
    if '--none' in argv:
        for doc in sorted(by_doc):
            none = sorted((i for i, lv in level.items() if lv == 'none' and ids[i] == doc),
                          key=lambda s: (s.split('-')[0], int(re.sub(r'\D', '', s.split('-')[1]))))
            if none:
                print(f'{doc}: ' + ' '.join(none))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
