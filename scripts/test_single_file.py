"""W-25: the single-file editor's start in a browser too old for it."""
import importlib.util
import os
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location(
    "build_single_file", os.path.join(HERE, "build-single-file.py"))
single = importlib.util.module_from_spec(spec)
spec.loader.exec_module(single)


class SingleFileStart(unittest.TestCase):
    def test_a_browser_too_old_is_told_so_first(self):
        js = single.start_script("AAAA")
        guard = js.index("typeof DecompressionStream === 'undefined'")
        self.assertLess(guard, js.index("new DecompressionStream"))
        self.assertIn("This browser is too old for Pixtorium", js)
        self.assertIn("Firefox 113", js)


if __name__ == "__main__":
    unittest.main()
