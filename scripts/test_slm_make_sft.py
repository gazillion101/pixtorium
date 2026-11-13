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

    def test_a_reply_in_another_script_is_dropped(self):
        ru = trace('r#0', 0)
        ru['reply']['choices'][0]['message']['content'] = 'Done: straightened it.'
        ok = trace('s#0', 0)
        ok['reply']['choices'][0]['message']['content'] = 'Готово: выпрямил.'
        results = [{'id': 'r', 'rep': 0, 'passed': True, 'split': 'train', 'lang': 'ru'},
                   {'id': 's', 'rep': 0, 'passed': True, 'split': 'train', 'lang': 'ru'}]
        self.assertEqual([r['case'] for r in slm_make_sft.build([ru, ok], results)], ['s#0'])
        self.assertTrue(slm_make_sft.in_its_language('fr', 'Done.'))
        self.assertTrue(slm_make_sft.in_its_language('ja', '正方形にしました'))



class Compact(unittest.TestCase):
    def test_the_compact_prompt_and_tools_replace_the_recorded_ones(self):
        row = {'case': 'a#0', 'messages': [{'role': 'system', 'content': 'long recipes'},
                                           {'role': 'user', 'content': 'warmer'},
                                           {'role': 'assistant', 'content': 'Done.'}],
               'tools': [{'name': 'apply', 'description': 'long', 'parameters': {}}]}
        compact = {'system': 'short', 'tools': [{'name': 'apply', 'description': 'Applies.'}]}
        out = slm_make_sft.compacted(row, compact)
        self.assertEqual(out['messages'][0], {'role': 'system', 'content': 'short'})
        self.assertEqual(out['messages'][1:], row['messages'][1:])
        self.assertEqual(out['tools'], compact['tools'])
        self.assertEqual(row['messages'][0]['content'], 'long recipes')


if __name__ == '__main__':
    unittest.main()
