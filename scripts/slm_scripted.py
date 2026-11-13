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
    else:
        script = Script(writer(), float(os.environ.get('SCRIPTED_CAP_USD', '1')))
        ThreadingHTTPServer(('127.0.0.1', a.port), make_handler(script)).serve_forever()


if __name__ == '__main__':
    main()
