#!/usr/bin/env python3
"""Refuses a training file that holds a held-out request.

The held-out tasks measure requests the small model has not seen; a
training row whose request is one of them (the same words) makes that
measure recall. Operations are not checked: every operation is trained
(the held-out families test new wording for them). Exits 1 and names a
few of the requests found.

  python3 scripts/slm_check_sft.py sft.jsonl tasks.json
"""
import json
import sys


def asked(row):
    """A training row's first request, without the editor's notes after it."""
    for m in row.get('messages', []):
        if m.get('role') == 'user':
            return norm(str(m.get('content', '')).split('\n\n[')[0])
    return ''


def norm(text):
    return ' '.join(text.split()).casefold()


def main(sft, tasks):
    held = {norm(t['prompt']): t['id'] for t in json.load(open(tasks, encoding='utf-8'))
            if t.get('split') == 'heldout'}
    found, rows = [], 0
    for line in open(sft, encoding='utf-8'):
        if not line.strip():
            continue
        rows += 1
        a = asked(json.loads(line))
        if a in held:
            found.append(held[a])
    if found:
        print(f'{sft}: {len(found)} of {rows} rows ask a held-out request: {sorted(set(found))[:5]}')
        return 1
    print(f'{sft}: {rows} rows, no held-out request among them')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1], sys.argv[2]))
