import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import slm_check_sft as m  # noqa: E402


def row(op, as_string=True):
    args = {'operation': op, 'parameters': {}}
    return {'messages': [
        {'role': 'user', 'content': 'make it look embossed\n\n[Open images: []]'},
        {'role': 'assistant', 'content': '', 'tool_calls': [
            {'type': 'function', 'function': {'name': 'apply',
                                              'arguments': json.dumps(args) if as_string else args}}]},
    ]}


class CheckSft(unittest.TestCase):
    def test_a_held_out_operation_is_found_in_either_argument_form(self):
        self.assertEqual(m.held_out_calls(row('emboss')), ['emboss'])
        self.assertEqual(m.held_out_calls(row('glow', as_string=False)), ['glow'])
        self.assertEqual(m.held_out_calls(row('light')), [])

    def test_a_file_with_one_is_refused_and_a_clean_one_passes(self):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, 'sft.jsonl')
            with open(p, 'w') as f:
                f.write(json.dumps(row('light')) + '\n')
            self.assertEqual(m.main(p), 0)
            with open(p, 'a') as f:
                f.write(json.dumps(row('posterize')) + '\n')
            self.assertEqual(m.main(p), 1)


if __name__ == '__main__':
    unittest.main()
