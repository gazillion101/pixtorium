#!/usr/bin/env python3
"""A recording proxy between the editor's assistant and a teacher model, for
collecting training traces (docs/design/assistant-small-model.md, section 6).

The editor is pointed at this proxy as a custom provider; the proxy forwards
each chat request to the teacher (adding the key, which is never written
anywhere), records the request and the reply in a JSONL file under the case
that is current, and keeps a running cost. Past the spend cap it answers 503
and the editor's run ends, so the cap is a hard stop.

  TRACE_UPSTREAM=https://api.deepseek.com/v1   # the teacher's API root
  TRACE_KEY=...                                # its key (read from the environment only)
  TRACE_OUT=traces.jsonl                       # one line per chat call
  TRACE_CAP_USD=5                              # hard spend cap
  TRACE_PRICE_IN=0.27 TRACE_PRICE_CACHED=0.07 TRACE_PRICE_OUT=1.10   # USD per million tokens
  TRACE_EXTRA='{"reasoning_effort": "low"}'   # optional: fields added to every request
  TRACE_SPENT=spent.txt                        # optional: the spend so far, kept across restarts
  python3 scripts/trace_proxy.py PORT

A runner sets the current case with `POST /_case {"id": ...}` and reads the
spend from `GET /_spent`.
"""
import json
import os
import sys
import threading
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class State:
    def __init__(self, upstream, key, out, cap, prices):
        self.upstream = upstream.rstrip('/')
        self.key = key
        self.out = out
        self.cap = cap
        self.prices = prices  # (input, cached input, output), USD per million tokens
        self.case = ''
        self.spent = 0.0
        self.calls = 0
        self.extra = {}  # fields added to every request (the teacher's own settings)
        self.spent_file = None  # where the spend is kept across restarts
        self.lock = threading.Lock()

    def cost(self, usage):
        p_in, p_hit, p_out = self.prices
        prompt = usage.get('prompt_tokens', 0)
        hit = usage.get('prompt_cache_hit_tokens', 0)
        out = usage.get('completion_tokens', 0)
        return ((prompt - hit) * p_in + hit * p_hit + out * p_out) / 1e6


def make_handler(state):
    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *a):  # keep the console quiet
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
                with state.lock:
                    self.send(200, {'spent': state.spent, 'calls': state.calls, 'cap': state.cap})
            else:
                self.send(404, {'error': 'not found'})

        def do_POST(self):
            n = int(self.headers.get('Content-Length', 0))
            raw = self.rfile.read(n)
            if self.path == '/_case':
                with state.lock:
                    state.case = json.loads(raw)['id']
                return self.send(200, {'ok': True})
            if not self.path.endswith('/chat/completions'):
                return self.send(404, {'error': 'not found'})
            with state.lock:
                if state.spent >= state.cap:
                    return self.send(503, {'error': {'message': 'the spend cap is reached'}})
            request = json.loads(raw)
            request.update(state.extra)
            request['stream'] = False
            req = urllib.request.Request(
                state.upstream + '/chat/completions', json.dumps(request).encode(),
                {'Content-Type': 'application/json', 'Authorization': f'Bearer {state.key}'})
            try:
                with urllib.request.urlopen(req, timeout=300) as r:
                    reply = json.loads(r.read())
            except urllib.error.HTTPError as e:
                return self.send(e.code, {'error': {'message': f'teacher answered {e.code}'}})
            except (urllib.error.URLError, TimeoutError) as e:
                return self.send(502, {'error': {'message': f'teacher unreachable: {e}'}})
            with state.lock:
                state.spent += state.cost(reply.get('usage', {}))
                state.calls += 1
                if state.spent_file:
                    with open(state.spent_file, 'w') as f:
                        f.write(f'{state.spent:.6f}\n')
                with open(state.out, 'a') as f:
                    f.write(json.dumps({'case': state.case, 'request': request, 'reply': reply}) + '\n')
            self.send(200, reply)

    return Handler


def serve(port, state):
    server = ThreadingHTTPServer(('127.0.0.1', port), make_handler(state))
    return server


def main():
    port = int(sys.argv[1])
    env = os.environ.get
    state = State(
        env('TRACE_UPSTREAM', 'https://api.deepseek.com/v1'), env('TRACE_KEY', ''),
        env('TRACE_OUT', 'traces.jsonl'), float(env('TRACE_CAP_USD', '5')),
        (float(env('TRACE_PRICE_IN', '0.27')), float(env('TRACE_PRICE_CACHED', '0.07')),
         float(env('TRACE_PRICE_OUT', '1.10'))))
    state.extra = json.loads(env('TRACE_EXTRA') or '{}')
    state.spent_file = env('TRACE_SPENT') or None
    if state.spent_file and os.path.exists(state.spent_file):
        state.spent = float(open(state.spent_file).read() or 0)
    if not state.key:
        sys.exit('TRACE_KEY is not set')
    serve(port, state).serve_forever()


if __name__ == '__main__':
    main()
