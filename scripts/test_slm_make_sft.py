import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import slm_make_sft  # noqa: E402


def trace(case, n):
    msgs = [{'role': 'system', 'content': 's'}, {'role': 'user', 'content': 'warmer'}]
    if n:
        msgs += [{'role': 'assistant', 'content': None, 'reasoning_content': 'x',
                  'tool_calls': [{'id': 'a', 'type': 'function', 'function': {'name': 'apply', 'arguments': '{"k": 1}'}}]},
                 {'role': 'tool', 'tool_call_id': 'a', 'content': 'done'}]
    return {'case': case, 'request': {'messages': msgs, 'tools': [{'type': 'function', 'function': {'name': 'apply'}}]},
            'reply': {'choices': [{'message': {'role': 'assistant', 'content': 'Done.'}}]}}


class MakeSft(unittest.TestCase):
    def test_keeps_the_last_call_of_passed_train_cases(self):
        traces = [trace('a#0', 0), trace('a#0', 1), trace('b#0', 0), trace('c#0', 0)]
        results = [{'id': 'a', 'rep': 0, 'passed': True, 'split': 'train'},
                   {'id': 'b', 'rep': 0, 'passed': False, 'split': 'train'},
                   {'id': 'c', 'rep': 0, 'passed': True, 'split': 'heldout'}]
        rows = slm_make_sft.build(traces, results)
        self.assertEqual([r['case'] for r in rows], ['a#0'])
        msgs = rows[0]['messages']
        self.assertEqual(msgs[-1], {'role': 'assistant', 'content': 'Done.'})
        call = msgs[2]['tool_calls'][0]['function']
        self.assertEqual(call['arguments'], {'k': 1})
        self.assertEqual(msgs[2]['content'], '')
        self.assertNotIn('reasoning_content', msgs[2])
        self.assertEqual(rows[0]['tools'], [{'name': 'apply'}])


if __name__ == '__main__':
    unittest.main()
