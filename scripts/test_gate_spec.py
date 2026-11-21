import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from gate_spec import needs_spec  # noqa: E402


class GateSpec(unittest.TestCase):
    def test_the_spec_and_the_code_it_checks_turn_the_check_on(self):
        for p in ['spec/History.agda', 'spec/Oracle.agda', 'Makefile', 'flake.lock',
                  'src/engine/mod.rs', 'src/engine/layers.rs', 'src/engine/workspace.rs',
                  'src/selection.rs', 'src/ui/doc.rs', 'src/ui/marquee.rs', 'src/ui/shell.rs',
                  'src/ui/spec_conformance.rs', 'src/assistant/policy.rs', 'src/assistant/mod.rs']:
            self.assertTrue(needs_spec([p]), p)

    def test_other_changes_do_not(self):
        for p in ['src/ops/blur.rs', 'src/ui/canvas.rs', 'docs/requirements/layers.md',
                  'spec/README.md', 'scripts/gate.sh', 'src/engine/layers_extra.rs', '']:
            self.assertFalse(needs_spec([p]), p)
        self.assertTrue(needs_spec(['src/ops/blur.rs', 'spec/Layers.agda']))


if __name__ == '__main__':
    unittest.main()
