"""D-22: scripts/sign.sh checks its inputs before it touches a file, and its
dry mode runs without any secret."""
import os
import shutil
import subprocess
import tempfile
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SIGN = os.path.join(ROOT, 'scripts', 'sign.sh')


def run(args, env=None, conf=None):
    e = dict(os.environ)
    e.pop('PIXTORIUM_SIGN_DRY', None)
    if conf is not None:
        e['PIXTORIUM_SIGN_CONF'] = conf
    e.update(env or {})
    return subprocess.run(['bash', SIGN, *args], env=e, capture_output=True, text=True)


class Sign(unittest.TestCase):
    def test_the_script_parses_and_says_its_usage(self):
        subprocess.run(['bash', '-n', SIGN], check=True)
        r = run([])
        self.assertEqual(r.returncode, 2)
        self.assertIn('scripts/sign.sh windows FILE...', r.stderr)

    def test_without_secrets_it_refuses_before_signing(self):
        with tempfile.TemporaryDirectory() as d:
            r = run(['windows', 'x.exe'], conf=d)
            self.assertEqual(r.returncode, 1)
            self.assertIn('sign.env', r.stderr)
            r = run(['macos', 'x.dmg'], conf=d)
            self.assertEqual(r.returncode, 1)
            self.assertIn('sign.env', r.stderr)

    def test_the_dry_run_signs_nothing_and_needs_no_secret(self):
        if not shutil.which('jsign'):
            self.skipTest('jsign is not installed here')
        with tempfile.TemporaryDirectory() as d:
            r = run(['windows', 'a.exe', 'b.exe'], env={'PIXTORIUM_SIGN_DRY': '1'}, conf=d)
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertIn('dry: would sign a.exe b.exe', r.stderr)

    def test_ready_answers_for_one_system(self):
        """The two systems are independent: a missing Azure secret does not
        stop the macOS signing, and the reason is said."""
        with tempfile.TemporaryDirectory() as d:
            r = run(['ready', 'windows'], conf=d)
            self.assertEqual(r.returncode, 1)
            self.assertIn('sign.env', r.stderr)
            if shutil.which('jsign'):
                with open(os.path.join(d, 'sign.env'), 'w') as f:
                    f.write('APPLE_TEAM_ID=T\n')
                r = run(['ready', 'windows'], conf=d)
                self.assertEqual(r.returncode, 1)
                self.assertIn('AZURE_TENANT_ID is not set', r.stderr)
            r = run(['ready', 'windows'], env={'PIXTORIUM_SIGN_DRY': '1'}, conf=d)
            self.assertEqual(r.returncode, 0 if shutil.which('jsign') else 1, r.stderr)
            r = run(['ready', 'linux'], conf=d)
            self.assertEqual(r.returncode, 1)
            self.assertIn('macos or windows', r.stderr)

    def test_macos_wants_the_tools_before_the_image(self):
        with tempfile.TemporaryDirectory() as d:
            r = run(['macos', os.path.join(d, 'none.dmg')], env={'PIXTORIUM_SIGN_DRY': '1'}, conf=d)
            self.assertEqual(r.returncode, 1)
            self.assertTrue('is not installed' in r.stderr or 'no ' in r.stderr, r.stderr)


if __name__ == '__main__':
    unittest.main()
