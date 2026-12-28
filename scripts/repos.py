#!/usr/bin/env python3
"""D-16 to D-19: Pixtorium's package channels, made from the installers in
dist/ and the list in deploy/downloads.json.

  repos.py apt  OUT       a signed apt repository (the .deb) under OUT
  repos.py rpm  OUT       a signed dnf/zypper repository (the .rpm) under OUT
  repos.py aur  OUT       the Arch User Repository's pixtorium-bin
                          (PKGBUILD and .SRCINFO)
  repos.py arch OUT       a signed pacman repository (built in an Arch
                          container, so it needs docker)
  repos.py cask OUT       the Homebrew tap's Casks/pixtorium.rb
  repos.py keyring OUT    the public signing key, armored and binary

The repositories are signed with the key in $PIXTORIUM_GNUPGHOME
(default ~/.config/pixtorium/repo-gnupg), made for this and nothing else.
scripts/publish_repos.sh uploads and pushes what this makes.
"""
import datetime
import gzip
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import xml.sax.saxutils as xs

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DIST = os.path.join(ROOT, 'dist')
SITE = 'https://pixtorium.com'
GNUPGHOME = os.environ.get('PIXTORIUM_GNUPGHOME') or os.path.expanduser('~/.config/pixtorium/repo-gnupg')


def version():
    with open(os.path.join(ROOT, 'Cargo.toml')) as f:
        return re.search(r'^version = "([^"]+)"', f.read(), re.M).group(1)


def listing():
    """deploy/downloads.json: {name: {size, sha256}} of the current version."""
    with open(os.path.join(ROOT, 'deploy', 'downloads.json')) as f:
        d = json.load(f)
    return d['version'], {x['name']: x for x in d['files']}


def run(*args, **kw):
    print('+', ' '.join(args))
    return subprocess.run(args, check=True, **kw)


def gpg(*args, **kw):
    env = dict(os.environ, GNUPGHOME=GNUPGHOME)
    return run('gpg', '--batch', '--yes', '--pinentry-mode', 'loopback', '--passphrase', '', *args,
               env=env, **kw)


def key_id():
    out = subprocess.run(['gpg', '--list-keys', '--with-colons'], check=True, capture_output=True,
                         text=True, env=dict(os.environ, GNUPGHOME=GNUPGHOME)).stdout
    return next(l.split(':')[9] for l in out.splitlines() if l.startswith('fpr:'))


def fresh(path):
    shutil.rmtree(path, ignore_errors=True)
    os.makedirs(path)
    return path


def sha256(path):
    h = hashlib.sha256()
    with open(path, 'rb') as f:
        for chunk in iter(lambda: f.read(1 << 20), b''):
            h.update(chunk)
    return h.hexdigest()


# --- the key ---------------------------------------------------------------

def keyring(out):
    """The public key, armored (for rpm, and for people to read) and binary
    (for apt's signed-by)."""
    os.makedirs(out, exist_ok=True)
    gpg('--armor', '--export', '--output', os.path.join(out, 'pixtorium.asc'), key_id())
    gpg('--export', '--output', os.path.join(out, 'pixtorium.gpg'), key_id())


# --- apt -------------------------------------------------------------------

def apt(out):
    """D-16: `deb [signed-by=…] https://pixtorium.com/downloads/apt stable main`."""
    deb = os.path.join(DIST, f'pixtorium_{version()}_amd64.deb')
    fresh(out)
    pool = os.path.join(out, 'pool', 'main')
    os.makedirs(pool)
    shutil.copy2(deb, pool)
    binary = os.path.join(out, 'dists', 'stable', 'main', 'binary-amd64')
    os.makedirs(binary)
    packages = subprocess.run(['apt-ftparchive', 'packages', 'pool'], cwd=out, check=True,
                              capture_output=True, text=True).stdout
    with open(os.path.join(binary, 'Packages'), 'w') as f:
        f.write(packages)
    with gzip.open(os.path.join(binary, 'Packages.gz'), 'wt') as f:
        f.write(packages)
    conf = os.path.join(out, 'release.conf')
    with open(conf, 'w') as f:
        f.write('APT::FTPArchive::Release {\nOrigin "Pixtorium";\nLabel "Pixtorium";\n'
                'Suite "stable";\nCodename "stable";\nArchitectures "amd64";\n'
                'Components "main";\nDescription "Pixtorium, an approachable AI-native image editor";\n}\n')
    release = subprocess.run(['apt-ftparchive', '-c', conf, 'release', 'dists/stable'], cwd=out,
                             check=True, capture_output=True, text=True).stdout
    os.remove(conf)
    d = os.path.join(out, 'dists', 'stable')
    with open(os.path.join(d, 'Release'), 'w') as f:
        f.write(release)
    gpg('--local-user', key_id(), '--armor', '--detach-sign', '--output',
        os.path.join(d, 'Release.gpg'), os.path.join(d, 'Release'))
    gpg('--local-user', key_id(), '--clearsign', '--output',
        os.path.join(d, 'InRelease'), os.path.join(d, 'Release'))
    keyring(out)
    return out


# --- dnf, zypper -------------------------------------------------------------

def rpm_fields(path):
    """What the repository's metadata says about a package."""
    def q(fmt):
        return subprocess.run(['rpm', '-qp', '--qf', fmt, path], check=True, capture_output=True,
                              text=True).stdout
    return {
        'name': q('%{NAME}'), 'version': q('%{VERSION}'), 'release': q('%{RELEASE}'),
        'arch': q('%{ARCH}'), 'summary': q('%{SUMMARY}'), 'description': q('%{DESCRIPTION}'),
        'url': q('%{URL}'), 'license': q('%{LICENSE}'),
        'size': q('%{SIZE}'), 'files': q('[%{FILENAMES}\n]').split('\n')[:-1],
        'requires': [r for r in q('[%{REQUIRENAME}\n]').split('\n') if r and not r.startswith('rpmlib(')],
    }


def repodata(pkg_dir, name):
    """primary, filelists and other, and repomd.xml, for the one package."""
    path = os.path.join(pkg_dir, name)
    f = rpm_fields(path)
    digest = sha256(path)
    when = int(os.path.getmtime(path))
    esc = xs.escape
    ver = f'<version epoch="0" ver="{esc(f["version"])}" rel="{esc(f["release"])}"/>'
    requires = ''.join(f'<rpm:entry name="{esc(r)}"/>' for r in sorted(set(f['requires'])))
    primary = (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<metadata xmlns="http://linux.duke.edu/metadata/common" '
        'xmlns:rpm="http://linux.duke.edu/metadata/rpm" packages="1">\n'
        f'<package type="rpm"><name>{esc(f["name"])}</name><arch>{f["arch"]}</arch>{ver}\n'
        f'<checksum type="sha256" pkgid="YES">{digest}</checksum>\n'
        f'<summary>{esc(f["summary"])}</summary><description>{esc(f["description"])}</description>\n'
        f'<packager>Pixtorium</packager><url>{esc(f["url"])}</url>\n'
        f'<time file="{when}" build="{when}"/>'
        f'<size package="{os.path.getsize(path)}" installed="{f["size"]}" archive="{f["size"]}"/>\n'
        f'<location href="{esc(name)}"/>\n'
        f'<format><rpm:license>{esc(f["license"])}</rpm:license>'
        f'<rpm:provides><rpm:entry name="{esc(f["name"])}" flags="EQ" epoch="0" '
        f'ver="{esc(f["version"])}" rel="{esc(f["release"])}"/></rpm:provides>'
        f'<rpm:requires>{requires}</rpm:requires>'
        + ''.join(f'<file>{esc(x)}</file>' for x in f['files'] if x.startswith(('/usr/bin/', '/usr/share/applications/')))
        + '</format></package>\n</metadata>\n')
    filelists = (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<filelists xmlns="http://linux.duke.edu/metadata/filelists" packages="1">\n'
        f'<package pkgid="{digest}" name="{esc(f["name"])}" arch="{f["arch"]}">{ver}'
        + ''.join(f'<file>{esc(x)}</file>' for x in f['files'])
        + '</package>\n</filelists>\n')
    other = (
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<otherdata xmlns="http://linux.duke.edu/metadata/other" packages="1">\n'
        f'<package pkgid="{digest}" name="{esc(f["name"])}" arch="{f["arch"]}">{ver}</package>\n'
        '</otherdata>\n')
    meta = os.path.join(pkg_dir, 'repodata')
    os.makedirs(meta)
    entries = []
    for kind, text in [('primary', primary), ('filelists', filelists), ('other', other)]:
        raw = text.encode()
        zipped = gzip.compress(raw, mtime=0)
        zsum = hashlib.sha256(zipped).hexdigest()
        fname = f'{zsum}-{kind}.xml.gz'
        with open(os.path.join(meta, fname), 'wb') as g:
            g.write(zipped)
        entries.append(
            f'<data type="{kind}"><checksum type="sha256">{zsum}</checksum>'
            f'<open-checksum type="sha256">{hashlib.sha256(raw).hexdigest()}</open-checksum>'
            f'<location href="repodata/{fname}"/><timestamp>{when}</timestamp>'
            f'<size>{len(zipped)}</size><open-size>{len(raw)}</open-size></data>')
    with open(os.path.join(meta, 'repomd.xml'), 'w') as g:
        g.write('<?xml version="1.0" encoding="UTF-8"?>\n'
                '<repomd xmlns="http://linux.duke.edu/metadata/repo" '
                'xmlns:rpm="http://linux.duke.edu/metadata/rpm">\n'
                f'<revision>{when}</revision>\n' + '\n'.join(entries) + '\n</repomd>\n')
    return meta


def rpm(out):
    """D-16: the package signed (gpgcheck) and the metadata signed
    (repo_gpgcheck)."""
    src = os.path.join(DIST, f'pixtorium-{version()}-1.x86_64.rpm')
    name = os.path.basename(src)
    fresh(out)
    dest = os.path.join(out, name)
    shutil.copy2(src, dest)
    run('rpmsign', '--addsign', '--define', f'_gpg_name {key_id()}',
        '--define', f'_gpg_path {GNUPGHOME}', '--define', f'__gpg {shutil.which("gpg") or "/usr/bin/gpg"}', dest, env=dict(os.environ, GNUPGHOME=GNUPGHOME))
    meta = repodata(out, name)
    gpg('--local-user', key_id(), '--armor', '--detach-sign', '--output',
        os.path.join(meta, 'repomd.xml.asc'), os.path.join(meta, 'repomd.xml'))
    keyring(out)
    with open(os.path.join(out, 'pixtorium.repo'), 'w') as f:
        f.write(f'[pixtorium]\nname=Pixtorium\nbaseurl={SITE}/downloads/rpm/\nenabled=1\n'
                f'gpgcheck=1\nrepo_gpgcheck=1\ngpgkey={SITE}/downloads/rpm/pixtorium.asc\n')
    return out


# --- Arch User Repository ------------------------------------------------------

def pkgbuild(ver, deb_sha, name='pixtorium-bin'):
    """D-17: pixtorium-bin unpacks the .deb: the same files as the .deb and
    .rpm, in /opt/pixtorium, with the two commands on the PATH. (D-21: our
    own repository's package is plain `pixtorium`, which stands for itself.)"""
    alias = "provides=('pixtorium')\nconflicts=('pixtorium')\n" if name.endswith('-bin') else ''
    return f'''# Maintainer: Igor Plotnikov <gazillion101@users.noreply.github.com>
pkgname={name}
_name=pixtorium
pkgver={ver}
pkgrel=1
pkgdesc="An approachable, AI-native image editor (open beta)"
arch=('x86_64')
url="{SITE}"
license=('LicenseRef-Pixtorium')
depends=('glibc' 'gcc-libs' 'vulkan-icd-loader' 'openmp')
optdepends=('openssl: for the server of the built-in model'
            'xdg-desktop-portal: file dialogs')
{alias}options=('!strip' '!debug')
source=("${{_name}}_${{pkgver}}_amd64.deb::{SITE}/downloads/${{_name}}_${{pkgver}}_amd64.deb")
sha256sums=('{deb_sha}')

package() {{
  bsdtar -xf data.tar.xz -C "$pkgdir"
  find "$pkgdir" -type d -exec chmod 755 {{}} +
  install -d "$pkgdir/usr/share/licenses/$pkgname"
  install -m644 "$pkgdir/opt/pixtorium/LICENSE" "$pkgdir/opt/pixtorium/NOTICE" \\
    "$pkgdir/usr/share/licenses/$pkgname/"
}}
'''


def srcinfo(ver, deb_sha):
    return f'''pkgbase = pixtorium-bin
\tpkgdesc = An approachable, AI-native image editor (open beta)
\tpkgver = {ver}
\tpkgrel = 1
\turl = {SITE}
\tarch = x86_64
\tlicense = LicenseRef-Pixtorium
\tdepends = glibc
\tdepends = gcc-libs
\tdepends = vulkan-icd-loader
\tdepends = openmp
\toptdepends = openssl: for the server of the built-in model
\toptdepends = xdg-desktop-portal: file dialogs
\tprovides = pixtorium
\tconflicts = pixtorium
\toptions = !strip
\toptions = !debug
\tsource = pixtorium_{ver}_amd64.deb::{SITE}/downloads/pixtorium_{ver}_amd64.deb
\tsha256sums = {deb_sha}

pkgname = pixtorium-bin
'''


def aur(out):
    ver, files = listing()
    sha = files[f'pixtorium_{ver}_amd64.deb']['sha256']
    os.makedirs(out, exist_ok=True)
    with open(os.path.join(out, 'PKGBUILD'), 'w') as f:
        f.write(pkgbuild(ver, sha))
    with open(os.path.join(out, '.SRCINFO'), 'w') as f:
        f.write(srcinfo(ver, sha))
    return out


# --- pacman ----------------------------------------------------------------------

def fingerprint():
    """The signing key's fingerprint, as published (deploy/signing-key.txt)."""
    with open(os.path.join(ROOT, 'deploy', 'signing-key.txt')) as f:
        return f.read().strip()


def pacman_setup():
    """D-21: what a person runs to add the repository (the download page
    shows it): trust the key, add the repository, install."""
    return f'''curl -fsSL {SITE}/downloads/arch/pixtorium.asc | sudo pacman-key --add -
sudo pacman-key --lsign-key {fingerprint()}
printf '\\n[pixtorium]\\nServer = {SITE}/downloads/arch/$arch\\n' | sudo tee -a /etc/pacman.conf
sudo pacman -Sy pixtorium'''


def arch(out):
    """D-21: `pixtorium-VERSION-1-x86_64.pkg.tar.zst` made from the PKGBUILD
    (the same one as the AUR's) in an Arch container, signed here, with the
    repository's database beside it; copies, not links (the bucket has no
    links)."""
    ver, files = listing()
    sha = files[f'pixtorium_{ver}_amd64.deb']['sha256']
    fresh(out)
    work = os.path.join(out, '_build')
    os.makedirs(work)
    with open(os.path.join(work, 'PKGBUILD'), 'w') as f:
        f.write(pkgbuild(ver, sha, name='pixtorium'))
    arch_dir = os.path.join(out, 'x86_64')
    os.makedirs(arch_dir)
    # makepkg refuses to run as root; the dependencies are put in first.
    run('docker', 'run', '--rm', '-e', f'HOST_UID={os.getuid()}', '-v', f'{work}:/pkg',
        '-v', f'{arch_dir}:/repo', 'archlinux:latest', 'bash', '-ec', """
pacman -Sy --noconfirm --needed base-devel vulkan-icd-loader openmp >/dev/null
useradd -m b
cp -r /pkg /home/b/pkg
chown -R b /home/b/pkg
su b -c "cd /home/b/pkg && makepkg -f --noconfirm"
cp /home/b/pkg/*.pkg.tar.zst /repo/
cd /repo
repo-add pixtorium.db.tar.zst *.pkg.tar.zst
chown -R $HOST_UID /repo
""")
    shutil.rmtree(work)
    for name in os.listdir(arch_dir):
        path = os.path.join(arch_dir, name)
        if name.endswith('.pkg.tar.zst'):
            gpg('--local-user', key_id(), '--detach-sign', '--output', path + '.sig', path)
        elif os.path.islink(path):
            target = os.path.realpath(path)
            os.remove(path)
            shutil.copy2(target, path)
    keyring(out)
    return out


# --- Homebrew --------------------------------------------------------------------

def cask_text(ver, dmg_sha):
    """D-18: the disk image's app, and pixtorium-mcp on the PATH. The app is
    ad-hoc signed (D-4), so the quarantine mark is cleared: it opens
    without the "Open Anyway" step."""
    return f'''cask "pixtorium" do
  version "{ver}"
  sha256 "{dmg_sha}"

  url "{SITE}/downloads/pixtorium-#{{version}}-macos-arm64.dmg"
  name "Pixtorium"
  desc "Approachable, AI-native image editor (open beta)"
  homepage "{SITE}/"

  livecheck do
    url "{SITE}/download/"
    regex(/pixtorium-(\\d+(?:\\.\\d+)+)-macos-arm64\\.dmg/i)
  end

  depends_on arch: :arm64
  depends_on macos: ">= :monterey"

  app "Pixtorium.app"
  binary "#{{appdir}}/Pixtorium.app/Contents/MacOS/pixtorium-mcp"

  postflight do
    system_command "/usr/bin/xattr",
                   args: ["-dr", "com.apple.quarantine", "#{{appdir}}/Pixtorium.app"]
  end

  zap trash: [
    "~/Library/Application Support/Pixtorium",
    "~/Library/Preferences/ai.yovico.pixtorium.plist",
  ]
end
'''


def cask(out):
    ver, files = listing()
    sha = files[f'pixtorium-{ver}-macos-arm64.dmg']['sha256']
    d = os.path.join(out, 'Casks')
    os.makedirs(d, exist_ok=True)
    with open(os.path.join(d, 'pixtorium.rb'), 'w') as f:
        f.write(cask_text(ver, sha))
    return out


if __name__ == '__main__':
    what, out = sys.argv[1], os.path.abspath(sys.argv[2])
    {'apt': apt, 'rpm': rpm, 'aur': aur, 'arch': arch, 'cask': cask, 'keyring': keyring}[what](out)
    print(out)
