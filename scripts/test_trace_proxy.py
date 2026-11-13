import json
import os
import tempfile
import sys
import threading
import unittest
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, HTTPServer

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import trace_proxy  # noqa: E402


class Teacher(BaseHTTPRequestHandler):
    seen = []

    def log_message(self, *a):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        Teacher.seen.append((self.path, self.headers['Authorization'], body))
        reply = json.dumps({
            'choices': [{'message': {'role': 'assistant', 'content': 'ok'}}],
            'usage': {'prompt_tokens': 1_000_000, 'prompt_cache_hit_tokens': 0, 'completion_tokens': 0}}).encode()
        self.send_response(200)
        self.send_header('Content-Length', str(len(reply)))
        self.end_headers()
        self.wfile.write(reply)


def post(url, body):
    req = urllib.request.Request(url, json.dumps(body).encode(), {'Content-Type': 'application/json'})
    return json.loads(urllib.request.urlopen(req).read())


class TraceProxy(unittest.TestCase):
    def setUp(self):
        self.teacher = HTTPServer(('127.0.0.1', 0), Teacher)
        threading.Thread(target=self.teacher.serve_forever, daemon=True).start()
        self.out = os.path.join(tempfile.mkdtemp(), 'traces.jsonl')
        self.state = trace_proxy.State(
            f'http://127.0.0.1:{self.teacher.server_port}/v1', 'secret-key', self.out, 0.5, (0.27, 0.07, 1.1))
        self.proxy = trace_proxy.serve(0, self.state)
        threading.Thread(target=self.proxy.serve_forever, daemon=True).start()
        self.base = f'http://127.0.0.1:{self.proxy.server_port}'
        Teacher.seen.clear()

    def tearDown(self):
        self.proxy.shutdown()
        self.teacher.shutdown()

    def test_records_the_case_and_never_the_key(self):
        post(self.base + '/_case', {'id': 'warmer-1'})
        reply = post(self.base + '/v1/chat/completions', {'messages': [{'role': 'user', 'content': 'hi'}], 'stream': True})
        self.assertEqual(reply['choices'][0]['message']['content'], 'ok')
        self.assertEqual(Teacher.seen[0][0], '/v1/chat/completions')
        self.assertEqual(Teacher.seen[0][1], 'Bearer secret-key')
        self.assertFalse(Teacher.seen[0][2]['stream'])
        text = open(self.out).read()
        row = json.loads(text)
        self.assertEqual(row['case'], 'warmer-1')
        self.assertEqual(row['request']['messages'][0]['content'], 'hi')
        self.assertNotIn('secret-key', text)

    def test_adds_the_teachers_own_settings_to_every_request(self):
        self.state.extra = {'reasoning_effort': 'low'}
        post(self.base + '/v1/chat/completions', {'messages': [], 'model': 'm'})
        self.assertEqual(Teacher.seen[0][2]['reasoning_effort'], 'low')
        self.assertEqual(Teacher.seen[0][2]['model'], 'm')

    def test_the_spend_is_kept_in_a_file(self):
        self.state.spent_file = os.path.join(os.path.dirname(self.out), 'spent.txt')
        post(self.base + '/v1/chat/completions', {'messages': []})
        self.assertAlmostEqual(float(open(self.state.spent_file).read()), 0.27)

    def test_stops_at_the_cap(self):
        ask = {'messages': []}
        post(self.base + '/v1/chat/completions', ask)  # 1 M tokens in: 0.27 USD
        post(self.base + '/v1/chat/completions', ask)  # 0.54 USD, past the 0.5 cap
        with self.assertRaises(urllib.error.HTTPError) as e:
            post(self.base + '/v1/chat/completions', ask)
        self.assertEqual(e.exception.code, 503)
        self.assertEqual(len(Teacher.seen), 2)
        spent = json.loads(urllib.request.urlopen(self.base + '/_spent').read())
        self.assertAlmostEqual(spent['spent'], 0.54)
        self.assertEqual(spent['calls'], 2)


if __name__ == '__main__':
    unittest.main()
