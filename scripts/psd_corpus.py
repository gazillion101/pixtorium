#!/usr/bin/env python3
"""The PSD import against Photoshop's own pictures (spec-assurance phase 3).

Each Photoshop file keeps, beside its layers, the picture Photoshop drew
from them. The corpus is the test files of two MIT-licensed projects,
pinned to a commit with each file's SHA-256 (scripts/psd_corpus.json); it
is fetched into a folder outside the repository and never committed.
examples/psd_fidelity.rs composites each file's layers and compares them
with that picture.

  python3 scripts/psd_corpus.py manifest   pin the files of the commits named
                                           in SOURCES (network; rewrites the json)
  python3 scripts/psd_corpus.py fetch      download what is missing, check hashes
  python3 scripts/psd_corpus.py run        the report: DIR/report.tsv
  python3 scripts/psd_corpus.py check      run, then fail if a file is worse
                                           than scripts/psd_corpus_baseline.tsv
  python3 scripts/psd_corpus.py update     run, and make that the baseline

DIR is $PSD_CORPUS or /mnt/large/psd-corpus. Run before landing a change to
the PSD import, the compositing, blend modes, masks, clipping, groups,
adjustments or layer styles: no file may get worse without a reason.
"""
import hashlib
import json
import os
import pathlib
import subprocess
import sys
import urllib.parse
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
MANIFEST = ROOT / 'scripts' / 'psd_corpus.json'
BASELINE = ROOT / 'scripts' / 'psd_corpus_baseline.tsv'
DIR = pathlib.Path(os.environ.get('PSD_CORPUS', '/mnt/large/psd-corpus'))
SOURCES = {
    'psd-tools': {'repo': 'psd-tools/psd-tools', 'commit': '6a827c19543106cd83a50fd830b07312df950531',
                  'license': 'MIT', 'under': ['tests/psd_files/']},
    'ag-psd': {'repo': 'Agamnentzar/ag-psd', 'commit': '57f821f40c0f3d1991efc5717be9709c3fb241d5',
               'license': 'MIT', 'under': ['test/read/', 'test/read-write/']},
}
# Worse: more than this many more points of pixels off, or levels of mean.
SLACK_OFF, SLACK_MEAN = 0.5, 0.5
# Why files are off that are not to be fixed (owner, 2026-11-07: the
# engine is no Photoshop clone): said in the report, never failed on.
KNOWN = {
    'knockout': 'knockout groups: not planned (#609)',
    'cmyk': 'CMYK adjustments: Photoshop adjusts the inks; not planned (#610)',
}


def get(url):
    req = urllib.request.Request(url, headers={'User-Agent': 'psd-corpus-fetch'})
    with urllib.request.urlopen(req, timeout=120) as r:
        return r.read()


def manifest():
    files = []
    for name, s in SOURCES.items():
        tree = json.loads(get(f"https://api.github.com/repos/{s['repo']}/git/trees/{s['commit']}?recursive=1"))
        for t in tree['tree']:
            p = t['path']
            if t['type'] == 'blob' and p.lower().endswith(('.psd', '.psb')) and any(p.startswith(u) for u in s['under']):
                raw = f"https://raw.githubusercontent.com/{s['repo']}/{s['commit']}/{urllib.parse.quote(p)}"
                data = get(raw)
                files.append({'source': name, 'path': p, 'file': f"{name}__{p.replace('/', '__').replace(' ', '_')}",
                              'sha256': hashlib.sha256(data).hexdigest(), 'size': len(data)})
                (DIR / 'files').mkdir(parents=True, exist_ok=True)
                (DIR / 'files' / files[-1]['file']).write_bytes(data)
    MANIFEST.write_text(json.dumps({'sources': SOURCES, 'files': files}, indent=1) + '\n')
    print(f'{len(files)} files pinned, {sum(f["size"] for f in files) / 1e6:.0f} MB')


def fetch():
    m = json.loads(MANIFEST.read_text())
    (DIR / 'files').mkdir(parents=True, exist_ok=True)
    got = 0
    for f in m['files']:
        dst = DIR / 'files' / f['file']
        if dst.exists() and hashlib.sha256(dst.read_bytes()).hexdigest() == f['sha256']:
            continue
        s = m['sources'][f['source']]
        data = get(f"https://raw.githubusercontent.com/{s['repo']}/{s['commit']}/{urllib.parse.quote(f['path'])}")
        if hashlib.sha256(data).hexdigest() != f['sha256']:
            sys.exit(f"{f['file']}: the download differs from the pinned SHA-256")
        dst.write_bytes(data)
        got += 1
    print(f"{len(m['files'])} files in {DIR / 'files'} ({got} downloaded)")
    return [DIR / 'files' / f['file'] for f in m['files']]


def run():
    files = fetch()
    target = pathlib.Path(os.environ.get('CARGO_TARGET_DIR') or ROOT / 'target')
    exe = target / 'release' / 'examples' / 'psd_fidelity'
    subprocess.run(['cargo', 'build', '--release', '--example', 'psd_fidelity', '-q'], cwd=ROOT, check=True)
    rows = []
    for i in range(0, len(files), 40):
        out = subprocess.run([str(exe)] + [str(p) for p in files[i:i + 40]], capture_output=True, text=True)
        rows += [l for l in out.stdout.splitlines() if l.strip()]
    (DIR / 'report.tsv').write_text('\n'.join(rows) + '\n')
    report(rows)
    return rows


def parse(rows):
    out = {}
    for l in rows:
        c = l.split('\t')
        if len(c) < 7:
            continue
        ok = c[1] == 'ok'
        out[c[0]] = {'ok': ok, 'off': float(c[4]) if ok else None, 'mean': float(c[5]) if ok else None,
                     'features': c[6]}
    return out


def report(rows):
    r = parse(rows)
    ok = [v for v in r.values() if v['ok']]
    off = [k for k, v in r.items() if v['ok'] and v['off'] > 1.0]
    blank = sum(1 for l in rows if l.split('\t')[1:2] == ['nopreview'])
    print(f'{len(r)} files: {len(ok)} compared, {blank} saved with no picture, {len(r) - len(ok) - blank} not read; '
          f'{len(off)} off on more than 1% of pixels (a channel over 24 levels)')
    by = {}
    for k in off:
        for f in r[k]['features'].split(',') if r[k]['features'] else ['(plain pixels)']:
            by[f] = by.get(f, 0) + 1
    for f, n in sorted(by.items(), key=lambda x: -x[1])[:15]:
        print(f'  {n:3}  {f}')


def check(update=False):
    rows = run()
    if update:
        BASELINE.write_text('\n'.join(rows) + '\n')
        print(f'baseline: {BASELINE}')
        return 0
    now, base = parse(rows), parse(BASELINE.read_text().splitlines())
    worse = []
    for k, b in base.items():
        n = now.get(k)
        if n is None or not b['ok']:
            continue
        if not n['ok']:
            worse.append(f'{k}: no longer read')
        elif n['off'] > b['off'] + SLACK_OFF or n['mean'] > b['mean'] + SLACK_MEAN:
            worse.append(f"{k}: off {b['off']:.2f} -> {n['off']:.2f} %, mean {b['mean']:.2f} -> {n['mean']:.2f}")
    if worse:
        print('Worse than the baseline:')
        print('\n'.join('  ' + w for w in worse))
        return 1
    print('no file worse than the baseline')
    return 0


if __name__ == '__main__':
    cmd = sys.argv[1] if len(sys.argv) > 1 else 'run'
    sys.exit({'manifest': lambda: manifest() or 0, 'fetch': lambda: fetch() and 0, 'run': lambda: run() and 0,
              'check': check, 'update': lambda: check(update=True)}[cmd]())
