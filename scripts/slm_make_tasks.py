#!/usr/bin/env python3
"""Writes the task list for scripts/trace_runner.py: what a novice might type,
in eight languages, for each kind of request the benchmark's checks can judge
(docs/design/assistant-small-model.md, sections 6 and 8).

The teacher model writes the requests (its terms allow training other
models on its output); the checks are the benchmark's, or "an operation was
used and the picture changed". Some whole families are held out, so the
held-out set also tests operations the training never showed.

  DEEPSEEK_API_KEY=... python3 scripts/slm_make_tasks.py tasks.json [--per-language 3]
  TASKS_URL=http://127.0.0.1:11434/v1 TASKS_MODEL=slm-teacher python3 scripts/slm_make_tasks.py tasks.json

TASKS_URL names any OpenAI-compatible server (a local teacher through
Ollama: nothing leaves this computer); without it, DeepSeek's API.

The benchmark's own sentences are never used as tasks. Written requests are
kept in tasks.cache/ and reused, so a second run costs nothing.
"""
import argparse
import json
import os
import random
import sys
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import assistant_bench as bench  # noqa: E402

LANGS = {'en': 'English', 'es': 'Spanish', 'ru': 'Russian', 'fr': 'French', 'de': 'German',
         'it': 'Italian', 'ar': 'Arabic', 'zh-Hans': 'Simplified Chinese', 'ja': 'Japanese'}
LANGS.pop('en')
LANGS = {'en': 'English', **LANGS}  # English first

PORTRAIT = 'portrait_1.jpg'

# (id, what the person wants, the check, image). A check naming a benchmark
# sentence reuses that case's check; {"called": [...]} needs the operation
# used and the picture changed.
FAMILIES = [(c[0].replace(' ', '-').replace('?', ''), c[0], c[0], None if len(c) < 3 else os.path.basename(c[2]))
            for c in bench.CASES if c[0] != 'what can you do?' and '/' not in c[0]]  # no folder paths
FAMILIES += [
    ('vignette', 'darken the corners of the picture', {'called': ['vignette']}, None),
    ('invert', 'invert the colors (a negative)', {'called': ['invert']}, None),
    ('pixelate', 'make it pixelated / a mosaic of squares', {'called': ['mosaic', 'mosaic_tiles']}, None),
    # Relief and Color relief look the same as Emboss: any of them does it.
    ('emboss', 'make it look embossed, like stamped metal', {'called': ['emboss', 'relief', 'color_relief']}, None),
    ('grain', 'add film grain', {'called': ['grain']}, None),
    ('posterize', 'reduce it to a few flat color levels (poster look)', {'called': ['posterize']}, None),
    ('oil', 'make it look like an oil painting', {'called': ['oil_paint']}, None),
    ('glow', 'add a soft dreamy glow', {'called': ['glow']}, None),
    ('watercolor', 'make it look like a watercolor', {'called': ['watercolor']}, None),
    ('motion', 'add motion blur, as if moving fast', {'called': ['motion_blur']}, None),
    ('blur', 'blur the whole picture', {'called': ['blur', 'lens_blur']}, None),
    ('dehaze', 'remove the haze or fog', {'called': ['dehaze']}, None),
    ('clarity', 'add punch and local detail', {'called': ['clarity']}, None),
    ('denoise', 'remove the noise / grain from a dark photo', {'called': ['reduce_noise', 'denoise']}, None),
    ('saturate', 'make the colors more saturated', {'called': ['hue_saturation', 'vibrance', 'brightness_contrast']}, None),
    ('skin', 'smooth the skin of the person', {'called': ['skin_makeup']}, PORTRAIT),
    ('teeth', 'whiten the teeth of the person', {'called': ['whiten_teeth']}, PORTRAIT),
    ('redeye', 'fix red eyes', {'called': ['red_eye']}, PORTRAIT),
    ('mirror', 'mirror the picture left to right', {'called': ['flip']}, None),
    ('curves', 'a gentle S-curve for more pop', {'called': ['curves', 'light']}, None),
]
HELD_OUT_FAMILIES = {'oil', 'glow', 'posterize', 'emboss', 'motion', 'watercolor'}
# The operations the held-out families use: never trained on, from the catalog either.
HELD_OUT_OPS = {'oil_paint', 'glow', 'posterize', 'emboss', 'relief', 'color_relief', 'motion_blur', 'watercolor'}
# Operations a request on one open picture cannot use: several pictures, or
# strokes, spots or points drawn by hand.
NOT_ALONE = {'calculate', 'exposure_fusion', 'focus_stack', 'panorama', 'stitch', 'combine_channels',
             'merge_to_hdr', 'match_colors', 'picture_hose', 'path_blur', 'liquify', 'heal',
             'remove_object', 'warp', 'rubber', 'custom_deform', 'gradient_line'}
FACE_OPS = {'beauty', 'reshape_face', 'skin_makeup', 'whiten_teeth', 'brighten_eyes', 'red_eye',
            'cartoon_portrait'}


def catalog_families(ops, covered):
    """One training family per catalog operation the families above do not
    already check for (so the model learns to find any operation, not a fixed
    few). `ops` is what the editor's list_operations returns."""
    out = []
    for o in ops:
        name = o['name']
        if name in covered or name in HELD_OUT_OPS or name in NOT_ALONE:
            continue
        first = o['description'].split('. ')[0].rstrip('.')
        out.append((f'op-{name}', f'{o["title"].lower()}: {first.lower()}', {'called': [name]},
                    PORTRAIT if name in FACE_OPS else None))
    return out


def catalog_tasks(families, langs_each, get):
    """Training tasks for `families`, `langs_each` languages each, the
    languages taken in turn so all of them are used alike. `get(fid, want)`
    gives the written requests by language."""
    codes = list(LANGS)
    tasks, k = [], 0
    for fid, want, check, image in families:
        got = get(fid, want)
        for _ in range(langs_each):
            lang = codes[k % len(codes)]
            k += 1
            text = (got.get(lang) or [''])[0].strip()
            if not text:
                continue
            task = {'id': f'{fid}-{lang}-0', 'family': fid, 'prompt': text, 'lang': lang,
                    'check': check, 'split': 'train'}
            if image:
                task['image'] = image
            tasks.append(task)
    return tasks


def endpoint():
    """(chat completions URL, model, headers): TASKS_URL's server, else DeepSeek's."""
    url = os.environ.get('TASKS_URL')
    if url:
        return (url.rstrip('/') + '/chat/completions', os.environ.get('TASKS_MODEL', 'slm-teacher'),
                {'Content-Type': 'application/json'})
    key = os.environ['DEEPSEEK_API_KEY']
    return ('https://api.deepseek.com/chat/completions', os.environ.get('TASKS_MODEL', 'deepseek-flash'),
            {'Content-Type': 'application/json', 'Authorization': f'Bearer {key}'})


def answer_json(text):
    """The JSON object in a reply (a local model may wrap it in a code fence)."""
    text = text.strip()
    if text.startswith('```'):
        text = text.split('\n', 1)[1].rsplit('```', 1)[0]
    return json.loads(text[text.index('{'):text.rindex('}') + 1])


def ask(prompt, key=None):
    url, model, headers = endpoint()
    body = {'model': model, 'temperature': 1.0, 'response_format': {'type': 'json_object'},
            'messages': [{'role': 'user', 'content': prompt}]}
    req = urllib.request.Request(url, json.dumps(body).encode(), headers)
    with urllib.request.urlopen(req, timeout=600) as r:
        return answer_json(json.loads(r.read())['choices'][0]['message']['content'])


def ask_retrying(prompt, key=None, tries=3):
    """[`ask`], asked again when a reply has no JSON in it (a local model
    sometimes answers empty or in words)."""
    for n in range(tries):
        try:
            return ask(prompt, key)
        except ValueError:
            if n == tries - 1:
                raise


def requests_for(fid, want, per, key, cache):
    path = os.path.join(cache, f'{fid}.json')
    if os.path.exists(path):
        return json.load(open(path))
    langs = ', '.join(f'"{k}" ({v})' for k, v in LANGS.items())
    got = ask_retrying(
        f'A person is using a photo editor with a chat assistant. They want to: {want}.\n'
        f'Write {per} different short requests they might type, for each language: {langs}. '
        'Vary them (terse, casual, polite, a different wording each) and write the way a native speaker '
        'types, not a translation of one sentence. No quotation marks around them, no names of '
        'program functions. Answer with a JSON object whose keys are the language codes and whose '
        f'values are lists of exactly {per} strings.', key)
    os.makedirs(cache, exist_ok=True)
    json.dump(got, open(path, 'w'), ensure_ascii=False, indent=1)
    return got


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('out')
    ap.add_argument('--per-language', type=int, default=3)
    ap.add_argument('--train', type=int, default=400, help='at most this many training tasks')
    ap.add_argument('--heldout', type=int, default=150, help='at most this many held-out tasks')
    ap.add_argument('--catalog', help="list_operations' answer (JSON): add a training family per operation")
    ap.add_argument('--catalog-langs', type=int, default=4, help='languages per catalog operation')
    a = ap.parse_args()
    key = None
    cache = os.path.join(os.path.dirname(os.path.abspath(a.out)), 'tasks.cache')
    benchmark = {c[0].lower() for c in bench.CASES}
    train, heldout = [], []
    for fid, want, check, image in FAMILIES:
        got = requests_for(fid, want, a.per_language, key, cache)
        for lang in LANGS:
            for i, text in enumerate(got.get(lang, [])[:a.per_language]):
                text = text.strip()
                if not text or text.lower() in benchmark:
                    continue
                task = {'id': f'{fid}-{lang}-{i}', 'family': fid, 'prompt': text, 'lang': lang, 'check': check}
                if image:
                    task['image'] = image
                # the last request of each language is held out, and so is every request of a held-out family
                held = fid in HELD_OUT_FAMILIES or i == a.per_language - 1
                task['split'] = 'heldout' if held else 'train'
                (heldout if held else train).append(task)
    rng = random.Random(0)
    rng.shuffle(train)
    rng.shuffle(heldout)
    tasks = train[:a.train] + heldout[:a.heldout]
    if a.catalog:
        text = open(a.catalog).read()
        ops = json.loads(text[text.index('['):text.rindex(']') + 1])
        covered = {n for _, _, c, _ in FAMILIES if isinstance(c, dict) for n in c['called']}
        fams = catalog_families(ops, covered)
        more = catalog_tasks(fams, a.catalog_langs, lambda f, w: requests_for(f, w, 1, key, cache))
        print(f'{len(fams)} catalog operations, {len(more)} more training tasks')
        tasks += more
    json.dump(tasks, open(a.out, 'w'), ensure_ascii=False, indent=1)
    print(f'{len(train[:a.train])} train, {len(heldout[:a.heldout])} held out, '
          f'{len({t["family"] for t in tasks if t["split"] == "heldout"})} held-out families')


if __name__ == '__main__':
    main()
