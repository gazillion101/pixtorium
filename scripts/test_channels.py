"""D-16 to D-18: the package channels' files, from a made-up release and a
key made for the test."""
import gzip
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import repos  # noqa: E402

VER = '9.8.7'


def sh(*a, **kw):
    subprocess.run(a, check=True, capture_output=True, **kw)


def gpg_version(text):
    """The (major, minor) of `gpg --version`'s first line; None if unread."""
    m = re.match(r'gpg \(GnuPG[^)]*\) (\d+)\.(\d+)', text)
    return (int(m.group(1)), int(m.group(2))) if m else None


def gpg_makes_keys():
    try:
        out = subprocess.run(['gpg', '--version'], capture_output=True, text=True).stdout
    except OSError:
        return False
    v = gpg_version(out)
    return v is not None and v >= (2, 1)


class GpgVersion(unittest.TestCase):
    def test_the_version_is_read_from_the_first_line(self):
        self.assertEqual(gpg_version('gpg (GnuPG/MacGPG2) 2.0.30\nlibgcrypt'), (2, 0))
        self.assertEqual(gpg_version('gpg (GnuPG) 2.4.7\n'), (2, 4))
        self.assertIsNone(gpg_version('something else'))


class Channels(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        # The keys are made as the release machine makes them, which needs
        # GnuPG 2.1 or later (an older one, as on some Macs, has no
        # --pinentry-mode).
        if not gpg_makes_keys():
            raise unittest.SkipTest('gpg 2.1 or later is not installed here')
        cls.tmp = tempfile.mkdtemp()
        cls.home = os.path.join(cls.tmp, 'gnupg')
        os.makedirs(cls.home, mode=0o700)
        sh('gpg', '--batch', '--pinentry-mode', 'loopback', '--passphrase', '', '--quick-generate-key',
           'Test <test@example.com>', 'rsa2048', 'sign', 'never', env=dict(os.environ, GNUPGHOME=cls.home))
        repos.GNUPGHOME = cls.home
        repos.DIST = os.path.join(cls.tmp, 'dist')
        os.makedirs(repos.DIST)
        repos.version = lambda: VER
        # A .deb and an .rpm that are only names and files.
        root = os.path.join(cls.tmp, 'root')
        os.makedirs(os.path.join(root, 'DEBIAN'))
        os.makedirs(os.path.join(root, 'usr', 'bin'))
        with open(os.path.join(root, 'usr', 'bin', 'pixtorium'), 'w') as f:
            f.write('#!/bin/sh\n')
        with open(os.path.join(root, 'DEBIAN', 'control'), 'w') as f:
            f.write(f'Package: pixtorium\nVersion: {VER}\nArchitecture: amd64\nMaintainer: T <t@e.com>\n'
                    'Description: test\n')
        sh('dpkg-deb', '--root-owner-group', '--build', root,
           os.path.join(repos.DIST, f'pixtorium_{VER}_amd64.deb'))
        top = os.path.join(cls.tmp, 'rpmbuild')
        os.makedirs(top)
        spec = os.path.join(top, 'p.spec')
        with open(spec, 'w') as f:
            f.write(f'Name: pixtorium\nVersion: {VER}\nRelease: 1\nSummary: test\nLicense: Proprietary\n'
                    'URL: https://example.com\nBuildArch: x86_64\n%description\ntest\n'
                    '%install\nmkdir -p %{buildroot}/usr/bin\necho x > %{buildroot}/usr/bin/pixtorium\n'
                    '%files\n/usr/bin/pixtorium\n')
        sh('rpmbuild', '-bb', '--define', f'_topdir {top}', spec)
        shutil.copy2(os.path.join(top, 'RPMS', 'x86_64', f'pixtorium-{VER}-1.x86_64.rpm'), repos.DIST)

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def test_apt_repository_is_signed_and_lists_the_package(self):
        out = os.path.join(self.tmp, 'apt')
        repos.apt(out)
        d = os.path.join(out, 'dists', 'stable')
        env = dict(os.environ, GNUPGHOME=self.home)
        sh('gpg', '--verify', os.path.join(d, 'Release.gpg'), os.path.join(d, 'Release'), env=env)
        sh('gpg', '--verify', os.path.join(d, 'InRelease'), env=env)
        deb = os.path.join(out, 'pool', 'main', f'pixtorium_{VER}_amd64.deb')
        packages = open(os.path.join(d, 'main', 'binary-amd64', 'Packages')).read()
        self.assertIn('Package: pixtorium', packages)
        self.assertIn(f'SHA256: {repos.sha256(deb)}', packages)
        release = open(os.path.join(d, 'Release')).read()
        packages_sum = repos.sha256(os.path.join(d, 'main', 'binary-amd64', 'Packages'))
        self.assertIn(packages_sum, release, 'Release must carry the checksum of Packages')
        self.assertTrue(os.path.getsize(os.path.join(out, 'pixtorium.gpg')) > 0)

    def test_rpm_repository_is_signed_and_its_metadata_agrees(self):
        out = os.path.join(self.tmp, 'rpm')
        repos.rpm(out)
        meta = os.path.join(out, 'repodata')
        sh('gpg', '--verify', os.path.join(meta, 'repomd.xml.asc'), os.path.join(meta, 'repomd.xml'),
           env=dict(os.environ, GNUPGHOME=self.home))
        ns = {'r': 'http://linux.duke.edu/metadata/repo'}
        data = {d.get('type'): d for d in ET.parse(os.path.join(meta, 'repomd.xml')).getroot().findall('r:data', ns)}
        self.assertEqual(set(data), {'primary', 'filelists', 'other'})
        for kind, d in data.items():
            path = os.path.join(out, d.find('r:location', ns).get('href'))
            raw = open(path, 'rb').read()
            self.assertEqual(hashlib.sha256(raw).hexdigest(), d.find('r:checksum', ns).text, kind)
            self.assertEqual(hashlib.sha256(gzip.decompress(raw)).hexdigest(),
                             d.find('r:open-checksum', ns).text, kind)
        rpm = os.path.join(out, f'pixtorium-{VER}-1.x86_64.rpm')
        primary = gzip.decompress(open(os.path.join(out, data['primary'].find('r:location', ns).get('href')), 'rb').read())
        self.assertIn(repos.sha256(rpm).encode(), primary, 'primary.xml must carry the signed package\'s checksum')
        signed = subprocess.run(['rpm', '-qp', '--qf', '%{RSAHEADER:pgpsig}', rpm], capture_output=True,
                                text=True).stdout
        self.assertNotIn('(none)', signed, 'the package is signed')
        self.assertIn('gpgcheck=1', open(os.path.join(out, 'pixtorium.repo')).read())

    def listing(self, ver='1.2.3'):
        return {f'pixtorium_{ver}_amd64.deb': {'sha256': 'a' * 64},
                f'pixtorium-{ver}-macos-arm64.dmg': {'sha256': 'b' * 64}}

    def test_aur_package_names_the_deb_and_its_checksum(self):
        build = repos.pkgbuild('1.2.3', 'a' * 64)
        self.assertIn('pkgver=1.2.3', build)
        self.assertIn("sha256sums=('" + 'a' * 64 + "')", build)
        self.assertIn('https://pixtorium.com/downloads/', build)
        info = repos.srcinfo('1.2.3', 'a' * 64)
        self.assertIn('\tpkgver = 1.2.3', info)
        self.assertIn('\tsha256sums = ' + 'a' * 64, info)
        # Single quotes in a PKGBUILD end the word: none inside the text.
        for line in build.splitlines():
            if line.startswith(('optdepends=', '            ')):
                self.assertEqual(line.count("'") % 2, 0, line)

    def test_the_pacman_package_stands_for_itself(self):
        # D-21: our repository's package is `pixtorium`; the AUR's is
        # `pixtorium-bin`, which provides and conflicts with it.
        ours = repos.pkgbuild('1.2.3', 'a' * 64, name='pixtorium')
        self.assertIn('pkgname=pixtorium\n', ours)
        self.assertNotIn('provides', ours)
        self.assertIn('provides=', repos.pkgbuild('1.2.3', 'a' * 64))
        self.assertIn('chmod 755', ours)

    def test_the_pacman_setup_trusts_the_published_key(self):
        fpr = repos.fingerprint()
        self.assertRegex(fpr, r'^[0-9A-F]{40}$')
        setup = repos.pacman_setup()
        self.assertIn(f'pacman-key --lsign-key {fpr}', setup)
        self.assertIn('downloads/arch/pixtorium.asc', setup)
        self.assertIn('$arch', setup)
        self.assertIn('pacman -Sy pixtorium', setup)

    def test_cask_names_the_dmg_checksum_and_the_commands(self):
        text = repos.cask_text('1.2.3', 'b' * 64)
        self.assertIn('version "1.2.3"', text)
        self.assertIn('sha256 "' + 'b' * 64 + '"', text)
        self.assertIn('depends_on arch: :arm64', text)
        self.assertIn('pixtorium-mcp', text)
        self.assertIn('com.apple.quarantine', text)

    def test_the_cask_and_aur_files_come_from_the_download_list(self):
        old = repos.listing
        repos.listing = lambda: ('1.2.3', self.listing())
        try:
            aur = repos.aur(os.path.join(self.tmp, 'aur'))
            tap = repos.cask(os.path.join(self.tmp, 'tap'))
        finally:
            repos.listing = old
        self.assertIn('a' * 64, open(os.path.join(aur, 'PKGBUILD')).read())
        self.assertIn('b' * 64, open(os.path.join(tap, 'Casks', 'pixtorium.rb')).read())


class Router(unittest.TestCase):
    """deploy/router.js leaves the package repositories' files alone (D-16):
    apt asks for `InRelease` and `Packages`, which have no extension."""

    def route(self, uri, host='pixtorium.com'):
        js = os.path.join(repos.ROOT, 'deploy', 'router.js')
        script = (f'eval(require("fs").readFileSync({json.dumps(js)}, "utf8"));'
                  f'console.log(JSON.stringify(handler({{request: {{uri: {json.dumps(uri)}, '
                  f'querystring: {{}}, headers: {{host: {{value: {json.dumps(host)}}}}}}}}})));')
        return json.loads(subprocess.run(['node', '-e', script], check=True, capture_output=True,
                                         text=True).stdout)

    def test_repository_files_are_served_as_they_are(self):
        for uri in ['/downloads/apt/dists/stable/InRelease', '/downloads/apt/dists/stable/Release',
                    '/downloads/rpm/repodata/repomd.xml', '/downloads/apt/pool/main/x.deb']:
            self.assertEqual(self.route(uri)['uri'], uri, uri)

    def test_pages_still_get_their_slash_and_index(self):
        self.assertEqual(self.route('/download')['statusCode'], 301)
        self.assertEqual(self.route('/download/')['uri'], '/download/index.html')


if __name__ == '__main__':
    unittest.main()
