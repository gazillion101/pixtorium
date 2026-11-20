#!/usr/bin/env python3
"""A constructed corpus for the small model: requests written backwards from
the calls, and the calls played into the real editor
(docs/design/assistant-small-model.md, section 16).

  plan   For every catalog operation, a writer model writes the requests a
         person might type in each of the nine languages, with the
         parameters each implies; the parameters are checked against the
         operation's schema. The result is a task file for
         scripts/trace_runner.py whose tasks carry their `plan`.

           python3 scripts/slm_scripted.py plan ops.json tasks.json [--per 2]

  serve  An OpenAI-compatible model server that answers the editor with a
         task's planned calls, one per turn, and then with a closing reply
         written by the writer model from the real transcript, in the
         request's language. Put scripts/trace_proxy.py in front of it to
         record the traces; the runner sets each task's plan with
         `POST /_plan {"id", "lang", "prompt", "calls": [...]}`.

           SCRIPTED_CAP_USD=1 python3 scripts/slm_scripted.py serve PORT

The writer is DeepSeek (DEEPSEEK_API_KEY) or any OpenAI-compatible server
(TASKS_URL, TASKS_MODEL), as for scripts/slm_make_tasks.py. Written requests
are kept in a cache folder next to the task file and reused.
"""
import argparse
import json
import os
import re
import sys
import threading
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import slm_make_tasks as tasks  # noqa: E402

COLOR = re.compile(r'^#[0-9a-fA-F]{6}$')


def valid_parameters(schema, given):
    """The parameters of `given` the operation's `schema` accepts: known
    names, the right type, inside the range or the list of choices; the
    others are left out (the operation then takes its default)."""
    out = {}
    for name, value in (given or {}).items():
        p = (schema or {}).get(name)
        if p is None:
            continue
        kind = p.get('type')
        if kind == 'integer':
            if isinstance(value, bool) or not isinstance(value, (int, float)) or value != int(value):
                continue
            value = int(value)
        elif kind == 'number':
            if isinstance(value, bool) or not isinstance(value, (int, float)):
                continue
        elif kind == 'boolean':
            if not isinstance(value, bool):
                continue
        elif kind == 'string':
            if not isinstance(value, str):
                continue
            if 'enum' in p and value not in p['enum']:
                continue
            if 'pattern' in p and not re.search(p['pattern'], value):
                continue
        else:
            continue  # arrays (points, strokes) are not written by hand
        if 'minimum' in p and value < p['minimum'] or 'maximum' in p and value > p['maximum']:
            continue
        out[name] = value
    return out


def playable(ops):
    """The operations a request on one open picture can call, outside the
    held-out ones."""
    return [o for o in ops if o['name'] not in tasks.HELD_OUT_OPS and o['name'] not in tasks.NOT_ALONE]


def plan_prompt(op, per):
    langs = ', '.join(f'"{k}" ({v})' for k, v in tasks.LANGS.items())
    params = json.dumps(op.get('parameters') or {}, ensure_ascii=False)
    return (
        'A photo editor has this operation:\n'
        f'name: {op["name"]}\ntitle: {op["title"]}\ndescription: {op["description"]}\n'
        f'parameters (JSON schema): {params}\n\n'
        f'Write {per} different requests a person might type to the editor\'s chat assistant that this '
        f'operation answers, for each language: {langs}. Each language gets its own situations and pictures, '
        'not translations of another\'s. Write as a native speaker types, terse or casual '
        'or polite, about what they want for their picture, never naming the operation or its parameters; '
        'vary how much they ask for ("a touch", "strongly"). Each request must be one this operation answers '
        'better than any everyday one (brightness, contrast, exposure, curves, saturation, white balance, '
        'blur, sharpen): name the look or the problem it alone fits, so a careful editor would pick exactly '
        'this operation. With each request give the parameters that '
        'fit it (only names from the schema, inside their ranges; leave out what the request does not '
        'imply). Answer with a JSON object whose keys are the language codes and whose values are lists of '
        f'exactly {per} objects {{"request": "...", "parameters": {{...}}}}.')


def plan_tasks(ops, per, get):
    """Training tasks with their plans. `get(op)` gives the writer's answer
    for one operation (language -> list of {request, parameters})."""
    out = []
    for op in playable(ops):
        got = get(op)
        for lang in tasks.LANGS:
            for i, item in enumerate((got.get(lang) or [])[:per]):
                if not isinstance(item, dict) or not str(item.get('request', '')).strip():
                    continue
                params = valid_parameters(op.get('parameters'), item.get('parameters'))
                args = {'operation': op['name']}
                if params:
                    args['parameters'] = params
                task = {'id': f's-{op["name"]}-{lang}-{i}', 'family': f's-{op["name"]}',
                        'prompt': item['request'].strip(), 'lang': lang, 'split': 'train',
                        'check': {'called': [op['name']]}, 'plan': [{'name': 'apply', 'arguments': args}]}
                if op['name'] in tasks.FACE_OPS:
                    task['image'] = tasks.PORTRAIT
                out.append(task)
    return out


# ---- areas and edits: requests that need a selection first -------------------

# (id, the select calls, what the area is called, the word the check looks
# for in the select, picture). Picture-independent: the editor finds them.
AREAS = [
    ('sky', [{'shape': 'sky', 'feather': 20}], 'the sky', 'sky', None),
    ('hair', [{'shape': 'person_part', 'part': 'hair', 'feather': 4}], "the person's hair", 'hair', 'portrait'),
    ('face', [{'shape': 'person_part', 'part': 'face_skin', 'feather': 4}], "the person's face", 'face', 'portrait'),
    ('skin', [{'shape': 'person_part', 'part': 'skin', 'feather': 4}], "the person's skin", 'skin', 'portrait'),
    ('clothes', [{'shape': 'person_part', 'part': 'clothes', 'feather': 4}], "the person's clothes", 'clothes',
     'portrait'),
    ('subject', [{'shape': 'subject', 'feather': 10}], 'the person (the main subject)', 'subject', 'portrait'),
    ('background', [{'shape': 'subject', 'feather': 10}, {'shape': 'invert'}],
     'the background (everything but the person)', 'subject', 'portrait'),
]

# (id, what it does, operation, parameters at a normal strength; numbers
# are scaled by the request's strength).
EDITS = [
    ('warmer', 'warmer', 'white_balance', {'method': 'manual', 'temperature': 30}),
    # In color: translated, a bare "cooler" became "more stylish".
    ('cooler', 'cooler in color (bluer, a colder tone)', 'white_balance', {'method': 'manual', 'temperature': -30}),
    ('redder', 'redder', 'color_balance', {'midtones_cyan_red': 40}),
    ('bluer', 'bluer', 'color_balance', {'midtones_yellow_blue': 40}),
    ('greener', 'greener', 'color_balance', {'midtones_magenta_green': 40}),
    ('darker', 'darker', 'light', {'exposure': -0.5}),
    ('brighter', 'brighter', 'light', {'exposure': 0.4}),
    ('contrast', 'more contrasty', 'light', {'contrast': 30}),
    ('colorful', 'more colorful', 'vibrance', {'vibrance': 40}),
    ('muted', 'less colorful, muted', 'vibrance', {'saturation': -40}),
    ('gray', 'black and white', 'black_and_white', {}),
    ('blur', 'blurred', 'blur', {'method': 'gaussian', 'radius': 8.0}),
    ('sharp', 'sharper', 'unsharp_mask', {'amount': 100}),
]

# Pairs never trained on, only judged: does the model put an area and an
# edit it knows together (owner: "will it make the sky red?").
HELD_OUT_PAIRS = {('sky', 'redder'), ('hair', 'greener'), ('background', 'gray'), ('clothes', 'cooler'),
                  ('face', 'warmer')}
STRENGTH = {1: 0.5, 2: 1.0, 3: 1.7}
# Pairs another recipe answers: a blurred background is a Lens blur focused on
# the person (the benchmark's case), not a blur of the inverted selection.
LEFT_OUT = {('background', 'blur')}


def scaled(params, strength):
    """`params` at a strength (1 a touch, 2 normal, 3 strong)."""
    k = STRENGTH.get(strength, 1.0)
    out = {}
    for name, v in params.items():
        if isinstance(v, bool) or not isinstance(v, (int, float)):
            out[name] = v
        elif isinstance(v, int):
            out[name] = max(-100, min(100, round(v * k)))
        else:
            out[name] = round(v * k, 2)
    return out


def grid_prompt(area, edit, per):
    langs = ', '.join(f'"{k}" ({v})' for k, v in tasks.LANGS.items())
    return (
        f'A person using a photo editor wants {area[2]} made {edit[1]} (only that part of the picture changes).\n'
        f'Write {per} different short requests they might type to the editor\'s chat assistant, for each '
        f'language: {langs}. Each language gets its own wording, not a translation of another\'s; terse, '
        'casual or polite; name the part of the picture plainly, as people do ("make the sky bluer"), and only now '
        'and then add that the rest stays as it is. With each request give its strength: 1 (a '
        'touch), 2 (normal) or 3 (strongly). Answer with a JSON object whose keys are the language codes and '
        f'whose values are lists of exactly {per} objects {{"request": "...", "strength": 1|2|3}}.')


def grid_tasks(per, get):
    """Tasks for every area and edit; the held-out pairs are judged only."""
    out = []
    for area in AREAS:
        for edit in EDITS:
            if (area[0], edit[0]) in LEFT_OUT:
                continue
            held = (area[0], edit[0]) in HELD_OUT_PAIRS
            got = get(area, edit)
            for lang in tasks.LANGS:
                items = (got.get(lang) or [])[:1 if held else per]
                for i, item in enumerate(items):
                    if not isinstance(item, dict) or not str(item.get('request', '')).strip():
                        continue
                    strength = item.get('strength') if item.get('strength') in STRENGTH else 2
                    calls = [{'name': 'select', 'arguments': a} for a in area[1]]
                    args = {'operation': edit[2]}
                    if edit[3]:
                        args['parameters'] = scaled(edit[3], strength)
                    calls.append({'name': 'apply', 'arguments': args})
                    task = {'id': f'g-{area[0]}-{edit[0]}-{lang}-{i}', 'family': f'g-{area[0]}-{edit[0]}',
                            'prompt': item['request'].strip(), 'lang': lang,
                            'split': 'heldout' if held else 'train',
                            'check': {'called': [edit[2]], 'selected': area[3]}, 'plan': calls}
                    if area[4] == 'portrait':
                        task['image'] = tasks.PORTRAIT
                    out.append(task)
    return out


# ---- the scripted server ----------------------------------------------------

REPLY = ('You are the assistant inside a photo editor. The person asked (in {lang}): {prompt}\n'
         'You did this, and the editor answered:\n{steps}\n\n'
         'Write your final reply to them, in the language of their request: one or two short sentences '
         'saying in plain words what you did (no names of tools, functions or parameters; numbers from the '
         "editor's answers are fine), and offering a natural next step such as more or less. If the editor "
         'reported a problem, say so plainly instead. Answer with the reply only.')


def next_call(plan, messages):
    """The planned call for this turn (the number of tool-calling turns so
    far picks it), or None when every call has been made."""
    made = sum(1 for m in messages if m.get('role') == 'assistant' and m.get('tool_calls'))
    return plan[made] if made < len(plan) else None


def steps_of(messages):
    """The calls made and the editor's answers, as lines for the reply writer."""
    lines = []
    for m in messages:
        if m.get('role') == 'assistant':
            for c in m.get('tool_calls') or []:
                f = c.get('function', {})
                lines.append(f'- called {f.get("name")} {f.get("arguments")}')
        elif m.get('role') == 'tool':
            lines.append(f'  editor: {str(m.get("content"))[:600]}')
    return '\n'.join(lines)


def completion(message, usage=None):
    return {'id': 'scripted', 'object': 'chat.completion', 'model': 'scripted',
            'choices': [{'index': 0, 'message': message,
                         'finish_reason': 'tool_calls' if message.get('tool_calls') else 'stop'}],
            'usage': usage or {'prompt_tokens': 0, 'completion_tokens': 0}}


class Script:
    def __init__(self, write, cap=1.0):
        self.write = write  # (prompt) -> (text, cost in USD)
        self.plan = {'calls': []}
        self.cap = cap
        self.spent = 0.0
        self.lock = threading.Lock()

    def answer(self, messages):
        with self.lock:
            plan = dict(self.plan)
        call = next_call(plan['calls'], messages)
        if call is not None:
            made = sum(1 for m in messages if m.get('role') == 'assistant' and m.get('tool_calls'))
            return completion({'role': 'assistant', 'content': '', 'tool_calls': [{
                'id': f'call_{made}', 'type': 'function',
                'function': {'name': call['name'], 'arguments': json.dumps(call['arguments'])}}]})
        if self.spent >= self.cap:
            raise RuntimeError('the reply writer spend cap is reached')
        text, cost = self.write(REPLY.format(lang=tasks.LANGS.get(plan.get('lang', 'en'), 'English'),
                                             prompt=plan.get('prompt', ''), steps=steps_of(messages)))
        with self.lock:
            self.spent += cost
        return completion({'role': 'assistant', 'content': text.strip()})


def writer():
    """(prompt) -> (text, cost): the writer model, one plain answer."""
    url, model, headers = tasks.endpoint()

    def write(prompt):
        body = {'model': model, 'temperature': 0.7, 'messages': [{'role': 'user', 'content': prompt}]}
        if 'deepseek' in url:
            body['reasoning_effort'] = 'low'
        req = urllib.request.Request(url, json.dumps(body).encode(), headers)
        with urllib.request.urlopen(req, timeout=300) as r:
            d = json.loads(r.read())
        u = d.get('usage', {})
        hit = u.get('prompt_cache_hit_tokens', 0)
        cost = ((u.get('prompt_tokens', 0) - hit) * 0.30 + hit * 0.006 + u.get('completion_tokens', 0) * 1.2) / 1e6
        return d['choices'][0]['message']['content'], cost
    return write


def make_handler(script):
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *a):
            pass

        def send(self, code, body):
            data = json.dumps(body).encode()
            self.send_response(code)
            self.send_header('Content-Type', 'application/json')
            self.send_header('Content-Length', str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            if self.path == '/_spent':
                return self.send(200, {'spent': script.spent, 'cap': script.cap})
            self.send(404, {'error': 'not found'})

        def do_POST(self):
            raw = self.rfile.read(int(self.headers.get('Content-Length', 0)) or 0)
            if self.path == '/_plan':
                with script.lock:
                    script.plan = json.loads(raw)
                return self.send(200, {'ok': True})
            if not self.path.endswith('/chat/completions'):
                return self.send(404, {'error': 'not found'})
            try:
                return self.send(200, script.answer(json.loads(raw).get('messages', [])))
            except Exception as e:
                return self.send(503, {'error': {'message': str(e)}})
    return Handler


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest='cmd', required=True)
    p = sub.add_parser('plan')
    p.add_argument('ops')
    p.add_argument('out')
    p.add_argument('--per', type=int, default=2, help='requests per language and operation')
    g = sub.add_parser('grid')
    g.add_argument('out')
    g.add_argument('--per', type=int, default=2, help='requests per language and pair')
    s = sub.add_parser('serve')
    s.add_argument('port', type=int)
    a = ap.parse_args()
    if a.cmd == 'plan':
        text = open(a.ops).read()
        ops = json.loads(text[text.index('['):text.rindex(']') + 1])
        cache = os.path.join(os.path.dirname(os.path.abspath(a.out)), 'scripted.cache')
        os.makedirs(cache, exist_ok=True)

        def get(op):
            path = os.path.join(cache, f'{op["name"]}.json')
            if os.path.exists(path):
                return json.load(open(path))
            got = tasks.ask_retrying(plan_prompt(op, a.per))
            json.dump(got, open(path, 'w'), ensure_ascii=False, indent=1)
            print('wrote', op['name'], flush=True)
            return got
        # The writer's answers, several at a time (each takes about 40 s).
        from concurrent.futures import ThreadPoolExecutor
        with ThreadPoolExecutor(8) as pool:
            written = dict(zip([o['name'] for o in playable(ops)], pool.map(get, playable(ops))))
        out = plan_tasks(ops, a.per, lambda op: written[op['name']])
        json.dump(out, open(a.out, 'w'), ensure_ascii=False, indent=1)
        print(f'{len(out)} tasks for {len(playable(ops))} operations')
    elif a.cmd == 'grid':
        cache = os.path.join(os.path.dirname(os.path.abspath(a.out)), 'grid.cache')
        os.makedirs(cache, exist_ok=True)

        def get(pair):
            area, edit = pair
            path = os.path.join(cache, f'{area[0]}-{edit[0]}.json')
            if os.path.exists(path):
                return json.load(open(path))
            got = tasks.ask_retrying(grid_prompt(area, edit, a.per))
            json.dump(got, open(path, 'w'), ensure_ascii=False, indent=1)
            print('wrote', area[0], edit[0], flush=True)
            return got
        from concurrent.futures import ThreadPoolExecutor
        pairs = [(ar, ed) for ar in AREAS for ed in EDITS]
        with ThreadPoolExecutor(8) as pool:
            written = dict(zip([(x[0], y[0]) for x, y in pairs], pool.map(get, pairs)))
        out = grid_tasks(a.per, lambda ar, ed: written[(ar[0], ed[0])])
        json.dump(out, open(a.out, 'w'), ensure_ascii=False, indent=1)
        held = sum(t['split'] == 'heldout' for t in out)
        print(f'{len(out) - held} training and {held} held-out tasks for {len(pairs)} pairs')
    else:
        script = Script(writer(), float(os.environ.get('SCRIPTED_CAP_USD', '1')))
        ThreadingHTTPServer(('127.0.0.1', a.port), make_handler(script)).serve_forever()


if __name__ == '__main__':
    main()
