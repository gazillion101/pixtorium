"""D-22: scripts/sign.sh checks its inputs before it touches a file, and its
dry mode runs without any secret."""
import glob
import os
import re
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

    def test_the_macos_image_is_rebuilt_with_its_links(self):
        """A small image with an app whose library is reached by a symbolic
        link: the dry flow opens it, builds the new volume and packs it, and
        the link is still a link (the bundle's seal records it as one)."""
        tools = ['mkfs.hfsplus', 'hfsplus', 'dmg', '7z']
        if not all(shutil.which(t) for t in tools):
            self.skipTest('the disk image tools are not installed here')
        env = dict(os.environ)
        env.pop('LD_LIBRARY_PATH', None)
        tool = lambda *a: subprocess.run(a, env=env, check=True, capture_output=True)
        with tempfile.TemporaryDirectory() as d:
            app = os.path.join(d, 'vol', 'Pixtorium.app', 'Contents')
            os.makedirs(os.path.join(app, 'MacOS'))
            os.makedirs(os.path.join(app, 'Resources'))
            with open(os.path.join(app, 'MacOS', 'pixtorium'), 'w') as f:
                f.write('#!/bin/sh\necho hi\n')
            os.chmod(os.path.join(app, 'MacOS', 'pixtorium'), 0o755)
            with open(os.path.join(app, 'Resources', 'lib.1.dylib'), 'w') as f:
                f.write('x' * 1000)
            os.symlink('lib.1.dylib', os.path.join(app, 'Resources', 'lib.dylib'))
            os.symlink('/Applications', os.path.join(d, 'vol', 'Applications'))
            hfs = os.path.join(d, 'in.hfs')
            with open(hfs, 'wb') as f:
                f.truncate(8 << 20)
            tool('mkfs.hfsplus', '-v', 'Pixtorium', hfs)
            tool('hfsplus', '--symlinks', 'clone_link', hfs, 'addall', os.path.join(d, 'vol'))
            dmg = os.path.join(d, 'in.dmg')
            tool('dmg', 'dmg', hfs, dmg)
            before = set(glob.glob('/tmp/tmp.*'))
            r = run(['macos', dmg], env={'PIXTORIUM_SIGN_DRY': '1'}, conf=d)
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertEqual(set(glob.glob('/tmp/tmp.*')) - before, set(), 'the work folder is removed')
            self.assertIn('dry: would sign and notarize', r.stderr)
            listing = subprocess.run(['7z', 'l', dmg], env=env, capture_output=True, text=True).stdout
            link = re.search(r'^.*\s(\d+)\s+\d+\s+\S*Pixtorium\.app/Contents/Resources/lib\.dylib$', listing, re.M)
            self.assertTrue(link, listing)
            self.assertLess(int(link.group(1)), 100, 'a link, not a copy of the library')
            self.assertTrue(re.search(r'\s1000\s+\d+\s+\S*Resources/lib\.1\.dylib$', listing, re.M), listing)
            self.assertTrue(re.search(r'\S*/Applications$', listing, re.M), listing)

    def test_macos_wants_the_tools_before_the_image(self):
        with tempfile.TemporaryDirectory() as d:
            r = run(['macos', os.path.join(d, 'none.dmg')], env={'PIXTORIUM_SIGN_DRY': '1'}, conf=d)
            self.assertEqual(r.returncode, 1)
            self.assertTrue('is not installed' in r.stderr or 'no ' in r.stderr, r.stderr)


if __name__ == '__main__':
    unittest.main()
