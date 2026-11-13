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


if __name__ == '__main__':
    unittest.main()
