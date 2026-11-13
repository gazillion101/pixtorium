#!/usr/bin/env python3
"""Turns recorded teacher traces into a training file
(docs/design/assistant-small-model.md, section 6).

A case's last chat call carries the whole conversation (the system prompt,
the tools, every earlier turn and tool result), so the case becomes one
example: that request's messages plus the reply. Only cases that passed their
check in the real editor and only train-split tasks are kept; tool-call
arguments become objects, as the model's chat template expects.

  python3 scripts/slm_make_sft.py traces.jsonl results.jsonl out.jsonl [--compact PROMPT.json]

With --compact (the JSON `pixtorium --assistant-prompt` prints), each
example's system prompt and tools are the compact ones a tuned model is sent
(AS-107); the rest of the conversation is as it was recorded.
"""
import json
import re
import sys

# The letters a reply in each of these languages must contain; Latin-script
# languages are not told apart this way.
SCRIPT = {'ru': re.compile('[\u0400-\u04ff]'), 'ar': re.compile('[\u0600-\u06ff]'),
          'zh-Hans': re.compile('[\u4e00-\u9fff]'), 'ja': re.compile('[\u3040-\u30ff\u4e00-\u9fff]')}


def in_its_language(lang, text):
    """Whether a final reply is written in the request's script (a teacher
    sometimes answers a Russian request in English: not to be learned)."""
    pat = SCRIPT.get(lang)
    return pat is None or bool(pat.search(text or ''))


def message(m):
    m = dict(m)
    calls = []
    for c in m.get('tool_calls') or []:
        f = dict(c['function'])
        if isinstance(f.get('arguments'), str):
            f['arguments'] = json.loads(f['arguments'] or '{}')
        calls.append({'type': 'function', 'function': f})
    if calls:
        m['tool_calls'] = calls
    m.pop('reasoning_content', None)
    if m.get('content') is None:
        m['content'] = ''
    return {k: v for k, v in m.items() if k in ('role', 'content', 'tool_calls', 'tool_call_id', 'name')}


def compacted(row, compact):
    """`row` with the compact system prompt and tools in place of the
    recorded ones."""
    messages = list(row['messages'])
    if messages and messages[0]['role'] == 'system':
        messages[0] = {'role': 'system', 'content': compact['system']}
    return {**row, 'messages': messages, 'tools': compact['tools']}


def build(traces, results):
    """Examples for the cases that passed. `traces` and `results` are lists
    of the rows the proxy and the runner write."""
    lang = {f'{r["id"]}#{r["rep"]}': r.get('lang', 'en') for r in results}
    passed = {f'{r["id"]}#{r["rep"]}' for r in results if r['passed'] and r['split'] == 'train'}
    last = {}
    for t in traces:
        if t['case'] in passed:
            last[t['case']] = t
    out = []
    for case, t in sorted(last.items()):
        req = t['request']
        reply = t['reply']['choices'][0]['message']
        if not in_its_language(lang.get(case, 'en'), reply.get('content')):
            continue
        out.append({'case': case, 'messages': [message(m) for m in req['messages']] + [message(reply)],
                    'tools': [x['function'] if 'function' in x else x for x in req.get('tools', [])]})
    return out


def main():
    args = sys.argv[1:]
    compact = None
    if '--compact' in args:
        i = args.index('--compact')
        compact = json.load(open(args[i + 1]))
        del args[i:i + 2]
    traces = [json.loads(line) for line in open(args[0])]
    results = [json.loads(line) for line in open(args[1])]
    rows = build(traces, results)
    if compact:
        rows = [compacted(r, compact) for r in rows]
    with open(args[2], 'w') as f:
        for r in rows:
            f.write(json.dumps(r, ensure_ascii=False) + '\n')
    print(f'{len(rows)} examples from {len(traces)} calls')


if __name__ == '__main__':
    main()
