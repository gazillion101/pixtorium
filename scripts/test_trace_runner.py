"""The runner's second try of the teacher: only the tasks every run of
which failed, numbered after their runs (docs/design/assistant-small-model.md,
section 8)."""
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import trace_runner as m  # noqa: E402


class Retries(unittest.TestCase):
    def test_only_tasks_that_never_passed_once_more(self):
        tasks = [{'id': 'a'}, {'id': 'b'}, {'id': 'c'}, {'id': 'd'}]
        rows = [{'id': 'a', 'rep': 0, 'passed': True},
                {'id': 'b', 'rep': 0, 'passed': False},
                {'id': 'c', 'rep': 0, 'passed': False}, {'id': 'c', 'rep': 1, 'passed': False},
                {'id': 'b', 'rep': 1, 'passed': True}]
        self.assertEqual([(t['id'], r) for t, r in m.retries(tasks, rows)], [('c', 2)])

    def test_a_task_never_run_is_not_a_retry(self):
        self.assertEqual(m.retries([{'id': 'x'}], []), [])



class Checks(unittest.TestCase):
    def test_an_area_edit_needs_its_select(self):
        check = m.check_for({'check': {'called': ['light'], 'selected': 'sky'}})
        edited = {'history': ['Select sky', 'Light'], 'calls': [('select', '{"shape": "sky"}'),
                                                                 ('apply', '{"operation": "light"}')]}
        whole = {'history': ['Light'], 'calls': [('apply', '{"operation": "light"}')]}
        self.assertTrue(check(edited))
        self.assertFalse(check(whole))


class Windows(unittest.TestCase):
    def test_a_state_file_of_its_own_keeps_two_runners_apart(self):
        import importlib
        from unittest import mock
        import adhoc
        with mock.patch.dict(os.environ, {'ADHOC_STATE': '/tmp/runner-a.json'}):
            self.assertEqual(importlib.reload(adhoc).STATE, '/tmp/runner-a.json')
        self.assertTrue(importlib.reload(adhoc).STATE.endswith('pixtorium-adhoc.json'))

    def test_a_run_stops_the_window_it_started(self):
        from unittest import mock
        with mock.patch.object(m.bench.os, 'kill') as kill, \
                mock.patch.object(m.bench.adhoc, 'load', return_value={'pid': 222}):
            m.bench.adhoc_stop(111)
        kill.assert_called_once_with(111, 15)


if __name__ == '__main__':
    unittest.main()
