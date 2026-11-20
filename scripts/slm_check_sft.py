#!/usr/bin/env python3
"""Refuses a training file whose calls use a held-out operation.

The held-out tasks measure operations the small model was never taught
(slm_make_tasks.HELD_OUT_OPS); a training row that calls one makes that
measure meaningless. Exits 1 and names the operations and a few requests.

  python3 scripts/slm_check_sft.py sft.jsonl
"""
import collections
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from slm_make_tasks import HELD_OUT_OPS  # noqa: E402


def held_out_calls(row):
    """The held-out operations a training row's calls use."""
    found = []
    for m in row.get('messages', []):
        for t in m.get('tool_calls') or []:
            f = t.get('function', t)
            a = f.get('arguments')
            if isinstance(a, str):
                try:
                    a = json.loads(a)
                except ValueError:
                    a = {}
            if f.get('name') in HELD_OUT_OPS:
                found.append(f['name'])
            if isinstance(a, dict) and a.get('operation') in HELD_OUT_OPS:
                found.append(a['operation'])
    return found


def main(path):
    ops, examples, rows = collections.Counter(), [], 0
    for line in open(path, encoding='utf-8'):
        if not line.strip():
            continue
        rows += 1
        row = json.loads(line)
        got = held_out_calls(row)
        if got:
            ops.update(got)
            if len(examples) < 3:
                asked = next((m['content'] for m in row['messages'] if m['role'] == 'user'), '')
                examples.append(str(asked).split('\n\n[')[0][:80])
    if ops:
        print(f'{path}: {sum(ops.values())} calls of held-out operations in {rows} rows: {dict(ops)}')
        for e in examples:
            print(f'  e.g. {e!r}')
        return 1
    print(f'{path}: {rows} rows, no held-out operation called')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1]))
