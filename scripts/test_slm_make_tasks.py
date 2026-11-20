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


OPS = [{'name': 'vignette', 'title': 'Vignette', 'description': 'Darkens the corners. More text.'},
       {'name': 'posterize', 'title': 'Posterize', 'description': 'Few levels.'},
       {'name': 'stitch', 'title': 'Stitch', 'description': 'Joins two pictures.'},
       {'name': 'halftone', 'title': 'Halftone', 'description': 'Printing dots. Of a screen.'},
       {'name': 'whiten_teeth', 'title': 'Whiten teeth', 'description': 'Whitens teeth.'}]


class Catalog(unittest.TestCase):
    def test_one_family_per_operation_not_held_out_covered_or_needing_more(self):
        fams = m.catalog_families(OPS, covered={'vignette'})
        self.assertEqual([f[0] for f in fams], ['op-halftone', 'op-whiten_teeth'])
        fid, want, check, image = fams[0]
        self.assertEqual(want, 'halftone: printing dots')
        self.assertEqual(check, {'called': ['halftone']})
        self.assertIsNone(image)
        self.assertEqual(fams[1][3], m.PORTRAIT)

    def test_emboss_takes_the_operations_that_look_the_same(self):
        # 2026-11-20: the tuned models chose Relief, which looks the same.
        check = next(c for f, _, c, _ in m.FAMILIES if f == 'emboss')
        self.assertEqual(set(check['called']), {'emboss', 'relief', 'color_relief'})

    def test_the_held_out_operations_are_never_trained_on(self):
        for fid, _, check, _ in m.FAMILIES:
            if isinstance(check, dict) and fid in m.HELD_OUT_FAMILIES:
                self.assertTrue(set(check['called']) <= m.HELD_OUT_OPS, fid)

    def test_tasks_take_the_languages_in_turn_and_are_all_training(self):
        fams = m.catalog_families(OPS, covered=set())
        got = {lang: [f'{lang} text'] for lang in m.LANGS}
        tasks = m.catalog_tasks(fams, 3, lambda f, w: got)
        langs = [t['lang'] for t in tasks]
        self.assertEqual(len(tasks), 9)
        self.assertEqual(set(langs), set(m.LANGS))
        self.assertTrue(all(t['split'] == 'train' for t in tasks))
        self.assertEqual(tasks[0]['prompt'], 'en text')
        self.assertEqual(len({t['id'] for t in tasks}), 9)


if __name__ == '__main__':
    unittest.main()
