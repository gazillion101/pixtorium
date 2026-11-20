import json
import os
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import slm_check_sft as m  # noqa: E402


def row(request):
    return {'messages': [
        {'role': 'user', 'content': request + '\n\n[Open images: []]'},
        {'role': 'assistant', 'content': '', 'tool_calls': [
            {'type': 'function', 'function': {'name': 'apply',
                                              'arguments': '{"operation": "emboss"}'}}]},
    ]}


class CheckSft(unittest.TestCase):
    def test_a_held_out_request_in_training_is_refused_and_an_operation_is_not(self):
        with tempfile.TemporaryDirectory() as d:
            tasks, sft = os.path.join(d, 'tasks.json'), os.path.join(d, 'sft.jsonl')
            json.dump([{'id': 'emboss-en-0', 'prompt': 'Make it  look embossed', 'split': 'heldout'},
                       {'id': 'light-en-0', 'prompt': 'Brighten it', 'split': 'train'}], open(tasks, 'w'))
            with open(sft, 'w') as f:
                f.write(json.dumps(row('Give it a stamped look')) + '\n')
                f.write(json.dumps(row('Brighten it')) + '\n')
            self.assertEqual(m.main(sft, tasks), 0)
            with open(sft, 'a') as f:
                f.write(json.dumps(row('make it look embossed')) + '\n')
            self.assertEqual(m.main(sft, tasks), 1)


if __name__ == '__main__':
    unittest.main()
