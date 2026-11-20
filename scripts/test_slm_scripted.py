"""The constructed corpus: parameters checked against an operation's schema,
tasks with their plans, and the scripted server playing them
(docs/design/assistant-small-model.md, section 16)."""
import json
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import slm_scripted as m  # noqa: E402

VIGNETTE = {'name': 'vignette', 'title': 'Vignette', 'description': 'Darkens the corners.',
            'parameters': {'amount': {'type': 'integer', 'minimum': -100, 'maximum': 100, 'default': -30},
                           'size': {'type': 'integer', 'minimum': 0, 'maximum': 100, 'default': 50},
                           'shape': {'type': 'string', 'enum': ['round', 'square']},
                           'color': {'type': 'string', 'pattern': '^#[0-9a-fA-F]{6}$'},
                           'soft': {'type': 'boolean'},
                           'points': {'type': 'array'}}}


class Parameters(unittest.TestCase):
    def test_what_the_schema_accepts_is_kept(self):
        got = m.valid_parameters(VIGNETTE['parameters'],
                                 {'amount': -15, 'size': 40.0, 'shape': 'round', 'color': '#00ff00', 'soft': True})
        self.assertEqual(got, {'amount': -15, 'size': 40, 'shape': 'round', 'color': '#00ff00', 'soft': True})
        self.assertIsInstance(got['size'], int)

    def test_the_rest_is_left_out(self):
        got = m.valid_parameters(VIGNETTE['parameters'], {
            'amount': -150, 'size': 4.5, 'shape': 'oval', 'color': 'green', 'soft': 'yes',
            'points': [[0, 0]], 'strength': 3})
        self.assertEqual(got, {})


class Plans(unittest.TestCase):
    def test_every_language_with_its_plan_and_no_held_out_operation(self):
        ops = [VIGNETTE, {'name': 'posterize', 'title': 'P', 'description': 'd.', 'parameters': {}},
               {'name': 'stitch', 'title': 'S', 'description': 'd.', 'parameters': {}}]
        written = {lang: [{'request': f'{lang} darker corners', 'parameters': {'amount': -50, 'x': 1}},
                          {'request': ' ', 'parameters': {}}] for lang in m.tasks.LANGS}
        out = m.plan_tasks(ops, 2, lambda op: written)
        self.assertEqual(len(out), len(m.tasks.LANGS))
        t = out[0]
        self.assertEqual(t['plan'], [{'name': 'apply', 'arguments': {'operation': 'vignette',
                                                                     'parameters': {'amount': -50}}}])
        self.assertEqual(t['check'], {'called': ['vignette']})
        self.assertEqual(t['split'], 'train')
        self.assertTrue(all(x['family'] == 's-vignette' for x in out))


class Server(unittest.TestCase):
    PLAN = {'id': 'a', 'lang': 'fr', 'prompt': 'coins plus sombres',
            'calls': [{'name': 'select', 'arguments': {'what': 'sky'}},
                      {'name': 'apply', 'arguments': {'operation': 'vignette'}}]}

    def test_the_calls_one_a_turn_then_the_reply(self):
        asked = []
        script = m.Script(lambda prompt: (asked.append(prompt) or 'Fait : coins assombris.', 0.001))
        script.plan = self.PLAN
        msgs = [{'role': 'user', 'content': 'coins plus sombres'}]
        first = script.answer(msgs)['choices'][0]['message']
        self.assertEqual(first['tool_calls'][0]['function']['name'], 'select')
        msgs += [first, {'role': 'tool', 'content': 'Selected the sky.'},
                 {'role': 'user', 'content': 'The changed area:'}]
        second = script.answer(msgs)['choices'][0]['message']
        self.assertEqual(json.loads(second['tool_calls'][0]['function']['arguments']), {'operation': 'vignette'})
        msgs += [second, {'role': 'tool', 'content': 'Applied Vignette.'}]
        last = script.answer(msgs)
        self.assertEqual(last['choices'][0]['message']['content'], 'Fait : coins assombris.')
        self.assertEqual(last['choices'][0]['finish_reason'], 'stop')
        self.assertIn('French', asked[0])
        self.assertIn('Applied Vignette.', asked[0])
        self.assertAlmostEqual(script.spent, 0.001)

    def test_past_the_cap_it_writes_no_reply(self):
        script = m.Script(lambda prompt: ('x', 1.0), cap=0.5)
        script.plan = {'calls': []}
        script.spent = 0.5
        with self.assertRaises(RuntimeError):
            script.answer([{'role': 'user', 'content': 'hi'}])



class Grid(unittest.TestCase):
    def test_strength_scales_the_numbers(self):
        self.assertEqual(m.scaled({'temperature': 30, 'method': 'manual'}, 1), {'temperature': 15, 'method': 'manual'})
        self.assertEqual(m.scaled({'exposure': -0.5}, 3), {'exposure': -0.85})
        self.assertEqual(m.scaled({'contrast': 80}, 3), {'contrast': 100})

    def test_every_pair_is_planned_and_the_held_out_pairs_only_judged(self):
        written = {lang: [{'request': f'{lang} a', 'strength': 1}, {'request': f'{lang} b', 'strength': 9}]
                   for lang in m.tasks.LANGS}
        out = m.grid_tasks(2, lambda area, edit: written)
        pairs = len(m.AREAS) * len(m.EDITS)
        held = [t for t in out if t['split'] == 'heldout']
        self.assertEqual(len(held), len(m.HELD_OUT_PAIRS) * len(m.tasks.LANGS))
        self.assertEqual(len(out) - len(held),
                         (pairs - len(m.HELD_OUT_PAIRS) - len(m.LEFT_OUT)) * 2 * len(m.tasks.LANGS))
        self.assertFalse([t for t in out if t['family'] == 'g-background-blur'])
        sky_red = [t for t in held if t['family'] == 'g-sky-redder'][0]
        self.assertEqual(sky_red['plan'], [
            {'name': 'select', 'arguments': {'shape': 'sky', 'feather': 20}},
            {'name': 'apply', 'arguments': {'operation': 'color_balance', 'parameters': {'midtones_cyan_red': 20}}}])
        self.assertEqual(sky_red['check'], {'called': ['color_balance'], 'selected': 'sky'})
        back = [t for t in out if t['family'] == 'g-background-darker'][1]
        self.assertEqual([c['arguments'].get('shape') for c in back['plan'][:2]], ['subject', 'invert'])
        self.assertEqual(back['plan'][2]['arguments']['parameters'], {'exposure': -0.5})  # strength 9: normal
        self.assertEqual(back['image'], m.tasks.PORTRAIT)


if __name__ == '__main__':
    unittest.main()


class Wording(unittest.TestCase):
    def test_cooler_is_asked_for_as_a_color(self):
        # 2026-11-20: a bare "cooler" came back translated as "more stylish".
        what = next(e[1] for e in m.EDITS if e[0] == 'cooler')
        self.assertIn('in color', what)
