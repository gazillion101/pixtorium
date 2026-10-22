"""The canvas fits the browser window (web/fit.js, docs/requirements/site.md W-18)."""
import json
import shutil
import subprocess
import unittest
from pathlib import Path

JS = Path(__file__).resolve().parent.parent / "web" / "fit.js"


def run(win):
    code = f"""
    const fit = require({json.dumps(str(JS))});
    const style = {{}};
    const doc = {{ getElementById: () => ({{ style }}) }};
    fit.fit({json.dumps(win)}, doc);
    console.log(JSON.stringify(style));
    """
    out = subprocess.run(["node", "-e", code], capture_output=True, text=True, check=True)
    return json.loads(out.stdout)


@unittest.skipUnless(shutil.which("node"), "node is not installed")
class Fit(unittest.TestCase):
    def test_a_window_smaller_than_the_viewport_wins(self):
        s = run({"innerWidth": 1280, "innerHeight": 800, "outerWidth": 942, "outerHeight": 613})
        self.assertEqual(s, {"width": "942px", "height": "613px"})

    def test_a_normal_window_is_left_alone(self):
        s = run({"innerWidth": 1280, "innerHeight": 720, "outerWidth": 1366, "outerHeight": 800})
        self.assertEqual(s, {"width": "", "height": ""})

    def test_zero_outer_size_is_ignored(self):
        s = run({"innerWidth": 390, "innerHeight": 700, "outerWidth": 0, "outerHeight": 0})
        self.assertEqual(s, {"width": "", "height": ""})

    def test_only_the_width_can_be_cut(self):
        s = run({"innerWidth": 1200, "innerHeight": 500, "outerWidth": 900, "outerHeight": 700})
        self.assertEqual(s, {"width": "900px", "height": ""})


if __name__ == "__main__":
    unittest.main()
