"""The task writer's reply parsing and the choice of the server that writes
the requests (docs/design/assistant-small-model.md, section 6)."""
import os
import sys
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import slm_make_tasks as m  # noqa: E402


class AnswerJson(unittest.TestCase):
    def test_a_plain_object(self):
        self.assertEqual(m.answer_json('{"en": ["a"]}'), {'en': ['a']})

    def test_a_code_fence_and_words_around_it(self):
        text = '```json\n{"en": ["darken the corners"], "ja": ["角を暗く"]}\n```'
        self.assertEqual(m.answer_json(text)['ja'], ['角を暗く'])
        self.assertEqual(m.answer_json('Here it is: {"es": ["x"]} done')['es'], ['x'])


class Endpoint(unittest.TestCase):
    def test_a_local_server_needs_no_key(self):
        env = {'TASKS_URL': 'http://127.0.0.1:11434/v1/', 'TASKS_MODEL': 'slm-teacher'}
        with mock.patch.dict(os.environ, env, clear=True):
            url, model, headers = m.endpoint()
        self.assertEqual(url, 'http://127.0.0.1:11434/v1/chat/completions')
        self.assertEqual(model, 'slm-teacher')
        self.assertNotIn('Authorization', headers)

    def test_without_one_it_is_deepseek_with_the_key(self):
        with mock.patch.dict(os.environ, {'DEEPSEEK_API_KEY': 'k'}, clear=True):
            url, model, headers = m.endpoint()
        self.assertIn('api.deepseek.com', url)
        self.assertEqual(headers['Authorization'], 'Bearer k')


if __name__ == '__main__':
    unittest.main()
