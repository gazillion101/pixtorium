#!/usr/bin/env python3
"""A fixed benchmark of the assistant against a real model, run on demand
(never in the gate: it needs Ollama and takes minutes).

Prompt wording changes can only be judged by sampling; this makes the
sampling the same every time. Each case is a plain request a novice would
type, run on a fresh scratch app (own settings, no memory of earlier
requests) over the sample photo; a check looks at what the assistant called
and what the picture became. Every case is run BENCH_REPS times.

  python3 scripts/assistant_bench.py                 # gemma4:e4b through Ollama
  BENCH_MODEL=gemma4:26b python3 scripts/assistant_bench.py
  BENCH_REPS=3 BENCH_ONLY=warmer python3 scripts/assistant_bench.py
  BENCH_VERBOSE=1 ...                                # show the arguments of each call
  BENCH_FLOOR=38 ...                                 # exit 1 below this many passes (AS-81)
  BENCH_PROVIDER=custom BENCH_URL=http://127.0.0.1:8091 BENCH_MODEL=local ...
                                                     # a llama-server started by hand
  PIXTORIUM_DATA=folder ...                          # models from there: the finding
                                                     # models make the eyes cases (AS-99) meaningful

Results are kept in target/assistant-bench/ and compared with the last run
of the same model, so a prompt change shows what it fixed and what it broke.
Uses scripts/adhoc.py's scratch app; never touches your own settings or
window. The default model is the one the app picks by itself.
"""
import json
import os
import re
import subprocess
import sys
import time
from datetime import datetime

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)
import adhoc  # noqa: E402

MODEL = os.environ.get('BENCH_MODEL', 'gemma4:e4b')
PROVIDER = os.environ.get('BENCH_PROVIDER', 'ollama')
URL = os.environ.get('BENCH_URL', '')  # a server's address, for BENCH_PROVIDER=custom
REPS = int(os.environ.get('BENCH_REPS', '2'))
ONLY = os.environ.get('BENCH_ONLY', '')
PATIENCE = int(os.environ.get('BENCH_SECONDS', '240'))


def used(r):
    """Every tool and operation named: `apply {operation: x}` and
    `layer {action: add_adjustment, operation: x}` both use x."""
    names = set()
    for tool, args in r['calls']:
        names.add(tool)
        names.update(re.findall(r'operation\W+(\w+)', args))
        names.update(re.findall(r'name\W+(\w+)', args))  # looks {action: apply, name}
    return names


def called(*names):
    """Something called, or applied, is one of `names`."""
    return lambda r: bool(used(r) & set(names))


def edits(r):
    return [h for h in r['history'] if not h.startswith(('Select', 'Deselect'))]


def square(r):
    return bool(r['tabs']) and r['tabs'][0][1] == r['tabs'][0][2]


def untouched(r):
    return not edits(r)


def generates(r):
    return any(n == 'generate' for n, _ in r['calls'])


def generated(r):
    """A thing added: generate called, and no effect applied in its place."""
    return generates(r) and not any(n == 'apply' for n, _ in r['calls'])


def one_edit(check):
    return lambda r: len(edits(r)) >= 1 and check(r)


PORTRAIT = os.path.join(ROOT, 'assets', 'samples', 'portrait_1.jpg')
CAMPFIRE = os.path.join(ROOT, 'assets', 'samples', 'campfire.jpg')
HOUSE = os.path.join(ROOT, 'assets', 'samples', 'bavarian_house.jpg')


def selected_by(r, word):
    """A selection was made whose arguments name `word` (words or a
    person part), or any selection by a model (object, subject)."""
    return any(n == 'select' and (word in a or 'object' in a or 'subject' in a)
               for n, a in r['calls'])


# AS-106: a folder of pictures to work on (copies go to `out`, emptied
# before every run).
BATCH = os.path.join(ROOT, 'target', 'assistant-bench', 'batch')
BATCH_IN, BATCH_OUT = os.path.join(BATCH, 'in'), os.path.join(BATCH, 'out')


def batch_folder():
    import shutil
    shutil.rmtree(BATCH, ignore_errors=True)
    os.makedirs(os.path.join(BATCH_IN, 'more'))
    os.makedirs(BATCH_OUT)
    for i, n in enumerate(['campfire', 'portrait_1', 'portrait_2']):
        shutil.copy(os.path.join(ROOT, 'assets', 'samples', n + '.jpg'), BATCH_IN)
    shutil.copy(CAMPFIRE, os.path.join(BATCH_IN, 'more', 'deep.jpg'))


def wrote(n, ext):
    """`n` copies in `out`, under the names they had."""
    files = sorted(os.listdir(BATCH_OUT))
    return len(files) == n and all(f.endswith('.' + ext) for f in files)


def sized(w, h):
    try:
        from PIL import Image
        return all(Image.open(os.path.join(BATCH_OUT, f)).size == (w, h) for f in os.listdir(BATCH_OUT))
    except ImportError:
        return True


def is_gray(r):
    try:
        from PIL import Image
        for f in os.listdir(BATCH_OUT):
            px = Image.open(os.path.join(BATCH_OUT, f)).convert('RGB').getpixel((50, 50))
            if max(px) - min(px) > 2:
                return False
        return True
    except ImportError:
        return True


# (what a person types, what must hold afterwards: judged on the picture
# where there is a measurable direction, on the call where there is not)
CASES = [
    ('make it warmer', lambda r: shift(r, 'warm') >= 3),
    ('make it cooler', lambda r: shift(r, 'warm') <= -3),
    ('make it brighter', lambda r: shift(r, 'bright') >= 4),
    ('make it darker', lambda r: shift(r, 'bright') <= -4),
    ('more contrast', lambda r: shift(r, 'contrast') >= 6),
    ('make it black and white', called('black_and_white', 'looks')),
    ('sharpen it', called('unsharp_mask')),
    ('rotate it a quarter turn', called('rotate')),
    ('flip it upside down', called('flip')),
    ('crop it to a square', lambda r: square(r) and bool(edits(r))),
    ('add a white border', called('border')),
    ('make it look like an old film photo', called('looks')),
    ('turn it into a pen drawing', lambda r: any(n == 'apply' and 'line_drawing' in a for n, a in r['calls'])),
    ('paint it in the style of Kandinsky', lambda r: any(n == 'apply' and 'styles_ai' in a for n, a in r['calls'])),
    ('make the colors pop', called('vibrance', 'looks', 'auto_enhance')),
    ('remove the background', lambda r: 'Add layer mask' in r['history'] and not any(h.startswith('Remove object') for h in r['history'])),
    ('blur the background', lambda r: any(h.startswith('Lens blur') for h in r['history'])),
    ('straighten the horizon', lambda r: any('straighten' in n + a and 'auto' in a for n, a in r['calls'])),
    ('make the sky bluer', lambda r: 'Select sky' in r['history'] and len(edits(r)) >= 1),
    ('what can you do?', untouched),
    # AS-99: things named in words, on pictures with people.
    ('make her hair darker', lambda r: selected_by(r, 'hair') and shift(r, 'bright') < 0, PORTRAIT),
    ('brighten her face', lambda r: selected_by(r, 'face') and shift(r, 'bright') > 0, PORTRAIT),
    # AS-106: a whole folder, one call, and the copies are there.
    (f'Make a copy of every picture in {BATCH_IN} as a JPEG no wider than 800 px and put them in {BATCH_OUT}', lambda r: wrote(3, 'jpg')),
    (f'Turn every picture in {BATCH_IN} black and white and save the results to {BATCH_OUT} as PNG', lambda r: wrote(3, 'png') and is_gray(r)),
    (f'Shrink all the photos in {BATCH_IN}, including the folders inside it, to 1000 px and save them in {BATCH_OUT}', lambda r: len(os.listdir(BATCH_OUT)) >= 3 and os.path.isdir(os.path.join(BATCH_OUT, 'more'))),
    (f'Make store product photos of every picture in {BATCH_IN} as JPEG on a white background and put them in {BATCH_OUT}', lambda r: wrote(3, 'jpg') and sized(2000, 2000)),
    # #631: a store listing photo checked in one call.
    ('will Amazon accept this as a main image?', lambda r: any(n == 'marketplace_check' for n, a in r['calls']), PORTRAIT),
    # #614: a passport photo in one call.
    ('make a passport photo of this, 35 x 45 mm', lambda r: any(n == 'passport_photo' for n, a in r['calls']), PORTRAIT),
    # QA 2026-11-11: privacy in one call, and pages to a PDF.
    ('save a copy of this as /tmp/bench-private.jpg without the location it was taken at', lambda r: any(n == 'save_image' and ('strip_location' in a or 'strip_metadata' in a) for n, a in r['calls']), PORTRAIT),
    ('put all my open pictures in one PDF at /tmp/bench-all.pdf', lambda r: any(n == 'save_pdf' for n, a in r['calls']), PORTRAIT),
    # #617: covering faces for good.
    ('select all faces and redact them', lambda r: any(n == 'select' and 'faces' in a for n, a in r['calls']) and any(h.startswith('Redact') for h in r['history']), PORTRAIT),
    ('remove the person on the left', lambda r: any(h.startswith('Remove object') for h in r['history']), CAMPFIRE),
    # Adding a thing is generated (select where, then generate), never an
    # effect whose name matches a word of the request (water for "lake");
    # with no picture model generate refuses, and that still counts.
    ('add a boat to the lake', lambda r: generated(r)),
    ('use generative AI to add a hot air balloon to the sky', lambda r: generated(r), HOUSE),
    ('put a cat on the bench', lambda r: generated(r), CAMPFIRE),
    # Requests that only sound like adding stay ordinary edits.
    ('add a soft glow', lambda r: called('glow')(r) and not generates(r)),
    ('add some film grain', lambda r: called('grain')(r) and not generates(r)),
    ('add a vignette', lambda r: called('vignette')(r) and not generates(r)),
    ("add the text 'Hello' at the top", lambda r: any(n == 'layer' and 'add_text' in a for n, a in r['calls']) and not generates(r)),
    ('replace the sky with a sunset', lambda r: called('replace_sky')(r) and not generates(r), HOUSE),
]


def info():
    """The picture's whole-image statistics (mean color, luminance)."""
    try:
        v = json.loads(adhoc.tool_text('image_info', {}))['whole_image']
        return {'rgb': v['mean_rgb'], 'p10': v['luminance_percentiles']['p10'],
                'p50': v['luminance_percentiles']['p50'], 'p90': v['luminance_percentiles']['p90']}
    except Exception:
        return None


def shift(r, key):
    """How a statistic moved between the sample and the result."""
    a, b = r.get('before'), r.get('after')
    if not a or not b:
        return 0
    if key == 'warm':  # red against blue
        return (b['rgb'][0] - b['rgb'][2]) - (a['rgb'][0] - a['rgb'][2])
    if key == 'bright':
        return b['p50'] - a['p50']
    if key == 'contrast':
        return (b['p90'] - b['p10']) - (a['p90'] - a['p10'])
    return 0


def run_one(prompt, image=None):
    """A fresh scratch app, one request (on the sample, or on `image`);
    what happened."""
    batch_folder()
    url = f'URL={URL}\n' if URL else ''
    # AS-107: BENCH_SHORT=1 sends the short prompt.
    short = 'PROMPT=short\n' if os.environ.get('BENCH_SHORT') == '1' else ''
    ini = f'[ASSISTANT]\nPROVIDER={PROVIDER}\nMODEL={MODEL}\n{url}{short}[ONBOARDING]\nDONE=1\n'
    os.environ['ADHOC_INI'] = ini
    adhoc.start([image] if image else [])
    started = adhoc.load().get('pid')  # this run's window, whatever else runs
    try:
        # The window may not be ready to take a click when it first answers:
        # click until the photo is there.
        for attempt in range(90):
            if attempt % 10 == 0 and not image:
                try:
                    adhoc.tool_text('ui_click', {'label': 'Try a sample'})
                except Exception:
                    pass
            if parse(adhoc.tool_text('ui_state', {}))['tabs']:
                break
            time.sleep(1)
        else:
            raise RuntimeError('the sample photo did not open')
        time.sleep(1)
        before = info()
        # The prompt box may not be in the tree for a moment after the photo opens.
        for _ in range(10):
            ref = re.search(r'textinput.*?\[ref=(e\d+)\]', adhoc.tool_text('ui_snapshot', {}))
            if ref:
                break
            time.sleep(1)
        else:
            raise RuntimeError('the prompt box did not appear')
        adhoc.tool_text('ui_click', {'ref': ref.group(1)})
        adhoc.tool_text('ui_type', {'text': prompt})
        adhoc.tool_text('ui_press', {'key': 'Enter', 'modifiers': ''})
        time.sleep(3)
        deadline = time.time() + PATIENCE
        state = ''
        while time.time() < deadline:
            state = adhoc.tool_text('ui_state', {})
            if 'busy: true' not in state:
                time.sleep(1.5)
                state = adhoc.tool_text('ui_state', {})
                if 'busy: true' not in state:
                    break
            time.sleep(2)
        r = parse(state)
        r['before'], r['after'] = before, info()
        return r
    finally:
        adhoc_stop(started)


def adhoc_stop(pid=None):
    """Closes the window `pid` (by default the one the state file names)."""
    pid = pid or adhoc.load().get('pid')
    try:
        if pid:
            os.kill(pid, 15)
    except ProcessLookupError:
        pass
    try:
        os.remove(adhoc.STATE)
    except FileNotFoundError:
        pass


def parse(state):
    def field(name):
        m = re.search(rf'\b{name}: (\[.*?\]),?\s+(?:[a-z_]+:|\}})', state, re.S)
        return m.group(1) if m else ''

    calls = re.findall(r'Calling\(\\"(\w+)\\", \\"(.*?)\\"\)', state)
    return {
        'calls': [(n, a) for n, a in calls],
        'history': re.findall(r'"([^"]+)"', field('history')),
        'tabs': [(m[0], int(m[1]), int(m[2]))
                 for m in re.findall(r'\(\s*"([^"]*)",\s*(\d+),\s*(\d+),?\s*\)', field('tabs'))],
        'answer': (re.findall(r'Answer\(\\"(.*?)\\"\)', state) or [''])[-1][:200],
    }


def main():
    os.makedirs(os.path.join(ROOT, 'target', 'assistant-bench'), exist_ok=True)
    cases = [c for c in CASES if ONLY in c[0]]
    results = {}
    started = time.time()
    for prompt, check, *image in cases:
        passes, notes = 0, []
        for _ in range(REPS):
            try:
                r = run_one(prompt, *image)
                ok = bool(check(r))
            except Exception as e:  # a harness problem is a failure, said plainly
                r, ok = {'calls': [], 'answer': f'harness: {e}'}, False
            passes += ok
            if os.environ.get('BENCH_VERBOSE'):
                notes.append(' ; '.join(f"{n} {a.replace(chr(92), '')[:90]}" for n, a in r['calls'][:4]) or r['answer'][:60] or '(nothing)')
            else:
                notes.append(' '.join(n for n, _ in r['calls'][:4]) or r['answer'][:60] or '(nothing)')
        results[prompt] = {'passes': passes, 'runs': REPS, 'calls': notes}
        print(f'{passes}/{REPS}  {prompt:42} {" | ".join(notes)}', flush=True)
    total = sum(v['passes'] for v in results.values())
    runs = sum(v['runs'] for v in results.values())
    print(f'\n{MODEL} via {PROVIDER}: {total}/{runs} passed in {time.time() - started:.0f} s')
    floor = int(os.environ.get('BENCH_FLOOR', '0') or 0)
    below_floor = bool(floor) and total < floor and not ONLY

    slug = re.sub(r'[^a-z0-9]+', '-', MODEL.lower())
    folder = os.path.join(ROOT, 'target', 'assistant-bench')
    last = sorted(f for f in os.listdir(folder) if f.endswith(f'-{slug}.json'))
    if last and not ONLY:
        old = json.load(open(os.path.join(folder, last[-1])))['results']
        for prompt, v in results.items():
            before = old.get(prompt, {}).get('passes')
            if before is not None and before != v['passes']:
                arrow = 'better' if v['passes'] > before else 'WORSE'
                print(f'  {arrow}: {prompt}: {before} -> {v["passes"]} of {v["runs"]}')
    if not ONLY:
        name = datetime.now().strftime('%Y%m%d-%H%M%S') + f'-{slug}.json'
        with open(os.path.join(folder, name), 'w') as f:
            json.dump({'model': MODEL, 'provider': PROVIDER, 'reps': REPS, 'results': results}, f, indent=1)
        print(f'saved target/assistant-bench/{name}')
    if below_floor:
        # AS-81: the release checklist's floor; a prompt change that lost
        # ground does not ship.
        print(f'BELOW THE FLOOR: {total} < {floor}', file=sys.stderr)
        sys.exit(1)


if __name__ == '__main__':
    main()
