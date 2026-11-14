#!/usr/bin/env python3
"""Runs a list of tasks through the real editor, for two jobs
(docs/design/assistant-small-model.md, sections 6 and 8):

  collect  the model is the teacher behind scripts/trace_proxy.py; every task
           that passes its check keeps its traces (the proxy records them
           under the task's id), the others are dropped.
  eval     the model is any server; only the pass rate and the time are kept.

A task file is JSON: a list of
  {"id": "warmer-fr-3", "prompt": "rends-la plus chaude", "lang": "fr",
   "split": "train" | "heldout",
   "check": "make it warmer"            # the benchmark case whose check applies
         or {"called": ["white_balance"]},   # or: an operation was used and the picture changed
   "image": "portrait_1.jpg"}           # optional, from assets/samples

  python3 scripts/trace_runner.py collect tasks.json --proxy 8094 --out run/
  python3 scripts/trace_runner.py eval tasks.json --url http://127.0.0.1:8093 \\
          --model name --split heldout --reps 3 --out run/

Results go to OUT/results.jsonl, one line per run, appended as they finish;
a task already in the file is skipped, so a crash is resumed by running the
same command again.
"""
import argparse
import json
import os
import sys
import time
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
sys.path.insert(0, HERE)
import assistant_bench as bench  # noqa: E402


def check_for(task):
    spec = task['check']
    if isinstance(spec, dict):
        edit = bench.one_edit(bench.called(*spec['called']))
        if 'selected' in spec:
            # An area first: the select named it (section 16, areas and edits).
            return lambda r: edit(r) and bench.selected_by(r, spec['selected'])
        return edit
    for case in bench.CASES:
        if case[0] == spec:
            return case[1]
    raise SystemExit(f'task {task["id"]}: no benchmark case "{spec}"')


def image_for(task):
    name = task.get('image')
    return os.path.join(ROOT, 'assets', 'samples', name) if name else None


def post(url, body):
    req = urllib.request.Request(url, json.dumps(body).encode(), {'Content-Type': 'application/json'})
    return urllib.request.urlopen(req, timeout=30).read()


def spent(proxy):
    return json.loads(urllib.request.urlopen(f'http://127.0.0.1:{proxy}/_spent', timeout=30).read())


def done_keys(path):
    if not os.path.exists(path):
        return set()
    return {(r['id'], r['rep']) for r in map(json.loads, open(path))}


def retries(tasks, rows):
    """(task, rep) for each task every run of which failed: one more run,
    numbered after the ones there are (a second try of the teacher: rejection
    sampling, docs/design/assistant-small-model.md section 8)."""
    runs, passed = {}, set()
    for r in rows:
        runs[r['id']] = max(runs.get(r['id'], -1), r['rep'])
        if r['passed']:
            passed.add(r['id'])
    return [(t, runs[t['id']] + 1) for t in tasks if t['id'] in runs and t['id'] not in passed]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('mode', choices=['collect', 'eval'])
    ap.add_argument('tasks')
    ap.add_argument('--proxy', type=int, help='collect: the proxy port')
    ap.add_argument('--url', help='eval: the model server, e.g. http://127.0.0.1:8093')
    ap.add_argument('--model', default='local')
    ap.add_argument('--split', default='')
    ap.add_argument('--reps', type=int, default=1)
    ap.add_argument('--out', required=True)
    ap.add_argument('--plan-url', help='collect: the scripted server (slm_scripted.py serve) told each plan')
    ap.add_argument('--shard', default='', help='I/N: only every Nth task from the Ith (runners side by side)')
    ap.add_argument('--retry-failed', action='store_true',
                    help='run once more only the tasks every run of which failed')
    ap.add_argument('--seconds', type=float, default=0, help='stop starting new runs after this many seconds')
    a = ap.parse_args()

    tasks = [t for t in json.load(open(a.tasks)) if not a.split or t['split'] == a.split]
    if a.shard:
        i, n = map(int, a.shard.split('/'))
        tasks = tasks[i::n]
    os.makedirs(a.out, exist_ok=True)
    # Its own scratch-window state: another runner may be going at once.
    bench.adhoc.STATE = os.path.join(os.path.abspath(a.out), 'adhoc.json')
    results = os.path.join(a.out, 'results.jsonl')
    skip = done_keys(results)
    bench.PROVIDER = 'custom'
    bench.MODEL = a.model
    bench.URL = f'http://127.0.0.1:{a.proxy}' if a.mode == 'collect' else a.url
    started = time.time()
    if a.retry_failed:
        rows = [json.loads(line) for line in open(results)] if os.path.exists(results) else []
        todo = retries(tasks, rows)
    else:
        todo = [(t, rep) for rep in range(a.reps) for t in tasks if (t['id'], rep) not in skip]
    for task, rep in todo:
        if a.seconds and time.time() - started > a.seconds:
            print('time is up', flush=True)
            return
        if a.mode == 'collect':
            try:
                s = spent(a.proxy)
            except OSError as e:
                sys.exit(f'the proxy does not answer: {e}')
            if s['spent'] >= s['cap']:
                print(f'the spend cap is reached ({s["spent"]:.2f} USD)', flush=True)
                return
            post(f'http://127.0.0.1:{a.proxy}/_case', {'id': f'{task["id"]}#{rep}'})
            if a.plan_url and 'plan' in task:
                post(a.plan_url + '/_plan', {'id': task['id'], 'lang': task.get('lang', 'en'),
                                             'prompt': task['prompt'], 'calls': task['plan']})
        t0 = time.time()
        try:
            r = bench.run_one(task['prompt'], image_for(task))
            ok = bool(check_for(task)(r))
        except (Exception, SystemExit) as e:  # a harness problem is a failure, said plainly
            r, ok = {'calls': [], 'answer': f'harness: {e}'}, False
        row = {'id': task['id'], 'rep': rep, 'split': task['split'], 'lang': task.get('lang', 'en'),
               'passed': ok, 'seconds': round(time.time() - t0, 1),
               'calls': [n for n, _ in r['calls']], 'answer': r.get('answer', '')[:120]}
        with open(results, 'a') as f:
            f.write(json.dumps(row, ensure_ascii=False) + '\n')
        print(('pass ' if ok else 'FAIL ') + task['id'], flush=True)
    rows = [json.loads(line) for line in open(results)]
    print(f'{sum(r["passed"] for r in rows)}/{len(rows)} passed')


if __name__ == '__main__':
    main()
