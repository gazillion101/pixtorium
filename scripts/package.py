#!/usr/bin/env python3
"""Builds Pixtorium's installers (docs/requirements/distribution.md), each
with llama.cpp's llama-server for the built-in model.

  package.py deb [--bins DIR]       dist/pixtorium_VERSION_amd64.deb
  package.py rpm [--bins DIR]       dist/pixtorium-VERSION-1.x86_64.rpm
  package.py windows ARCH --bins DIR
                                    dist/pixtorium-VERSION-windows-ARCH-setup.exe
                                    (ARCH x64 or arm64; NSIS, here or on Windows)
  package.py macos ARCH             dist/pixtorium-VERSION-macos-ARCH.dmg
                                    (ARCH arm64 or x64; run on a Mac)
  package.py linux                  dist/pixtorium-VERSION-linux-x64.tar.gz
  package.py appimage [--bins DIR]  dist/pixtorium-VERSION-x86_64.AppImage

--bins is where the built pixtorium and pixtorium-mcp are (default: a
release build here, target/release). Models are not included: the app
downloads them when first used. Nothing is signed (D-5); the Mac app gets
an ad-hoc signature (D-4).
"""
import hashlib
import io
import os
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import urllib.request
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DIST = os.path.join(ROOT, 'dist')
LLAMA = 'b11515'  # llama.cpp release to ship
# OM-29: stable-diffusion.cpp's sd-server, the picture generator on this
# computer. Windows ships the project's own Vulkan release (pinned by digest);
# Linux and macOS are built from the same tag by scripts/build_sd.sh into
# build/sd/<platform>/ (the release has nothing that runs on older systems).
SD = 'master-1088-32d516c'
SD_WINDOWS = ('sd-master-32d516c-bin-win-vulkan-x64.zip',
              '956853799eb2af71a02c8088ac88ad96978cda902277de75feef8dcf918e7dfc')
ASSETS = {
    'linux-x64': f'llama-{LLAMA}-bin-ubuntu-vulkan-x64.tar.gz',
    'macos-arm64': f'llama-{LLAMA}-bin-macos-arm64.tar.gz',
    'macos-x64': f'llama-{LLAMA}-bin-macos-x64.tar.gz',
    'windows-x64': f'llama-{LLAMA}-bin-win-vulkan-x64.zip',
    'windows-arm64': f'llama-{LLAMA}-bin-win-vulkan-arm64.zip',
}
# D-16: the tool that makes an AppImage, pinned to a release (the
# "continuous" build is a moving name): the file is checked against the
# digest GitHub publishes for that release's asset.
APPIMAGETOOL = ('https://github.com/AppImage/appimagetool/releases/download/1.9.1/'
                'appimagetool-x86_64.AppImage')
APPIMAGETOOL_SHA256 = 'ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0'
SUMMARY = 'An approachable, AI-native image editor'
DESCRIPTION = ('Pixtorium edits photos and pictures: layers and PSD, adjustments '
               'and looks, retouching, artistic effects, on-device AI and asking '
               'in words, and a connection for AI agents (MCP). Open beta.')
MIME = ['image/png', 'image/jpeg', 'image/webp', 'image/tiff', 'image/bmp', 'image/gif',
        'image/heic', 'image/heif', 'image/vnd.adobe.photoshop', 'image/x-portable-anymap']


def version():
    with open(os.path.join(ROOT, 'Cargo.toml')) as f:
        return re.search(r'^version = "([^"]+)"', f.read(), re.M).group(1)


def run(*args, **kw):
    print('+', ' '.join(args))
    subprocess.run(args, check=True, **kw)


def fetch_llama(which, dest):
    url = f'https://github.com/ggml-org/llama.cpp/releases/download/{LLAMA}/{ASSETS[which]}'
    cache = os.path.join(DIST, 'cache', ASSETS[which])
    if not os.path.exists(cache):
        print('fetching', url)
        os.makedirs(os.path.dirname(cache), exist_ok=True)
        data = urllib.request.urlopen(url, timeout=600).read()
        with open(cache, 'wb') as f:
            f.write(data)
    with open(cache, 'rb') as f:
        data = f.read()
    os.makedirs(dest, exist_ok=True)
    if url.endswith('.zip'):
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            members = z.namelist()
            z.extractall(dest)
    else:
        with tarfile.open(fileobj=io.BytesIO(data)) as t:
            members = t.getnames()
            t.extractall(dest, filter='tar')
    # Flatten the release's top folder.
    tops = {m.split('/')[0] for m in members if '/' in m}
    for top in tops:
        inner = os.path.join(dest, top)
        if os.path.isdir(inner):
            for name in os.listdir(inner):
                shutil.move(os.path.join(inner, name), os.path.join(dest, name))
            os.rmdir(inner)
    # Keep the server and its libraries, not the other tools.
    keep = re.compile(r'^(llama-server(\.exe)?|.*\.(so(\.\d+)*|dylib|dll)|LICENSE.*)$')
    # The other tools' own libraries (llama-cli-impl.dll, ...): the server
    # needs only its own.
    other = re.compile(r'^(lib)?llama-(?!server-)[a-z-]+-impl\.')
    for name in os.listdir(dest):
        p = os.path.join(dest, name)
        if os.path.islink(p) or os.path.isfile(p):
            if not keep.match(name) or other.match(name):
                os.remove(p)


def fetch_sd(which, dest):
    """The picture generator's server into `dest`; where there is none for
    this platform the package goes without (the app says picture making is
    not available there)."""
    import hashlib
    if which == 'windows-x64':
        name, digest = SD_WINDOWS
        url = f'https://github.com/leejet/stable-diffusion.cpp/releases/download/{SD}/{name}'
        cache = os.path.join(DIST, 'cache', name)
        if not os.path.exists(cache):
            print('fetching', url)
            os.makedirs(os.path.dirname(cache), exist_ok=True)
            with open(cache, 'wb') as f:
                f.write(urllib.request.urlopen(url, timeout=600).read())
        with open(cache, 'rb') as f:
            data = f.read()
        if hashlib.sha256(data).hexdigest() != digest:
            raise SystemExit(f'{name}: the digest is not the pinned one')
        os.makedirs(dest, exist_ok=True)
        keep = re.compile(r'^(sd-server\.exe|.*\.dll|.*\.txt)$')
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            for n in z.namelist():
                if keep.match(os.path.basename(n)) and '/' not in n.strip('/'):
                    z.extract(n, dest)
        return True
    built = os.path.join(ROOT, 'build', 'sd', which)
    if not os.path.isfile(os.path.join(built, 'sd-server')):
        print(f'no picture generator for {which}: run scripts/build_sd.sh {which}; going without')
        return False
    shutil.copytree(built, dest, dirs_exist_ok=True)
    return True


def bins_dir(args, exe=''):
    """Where the built binaries are: --bins DIR, or a release build here."""
    if '--bins' in args:
        return os.path.abspath(args[args.index('--bins') + 1])
    run('cargo', 'build', '--release', '--bins', cwd=ROOT)
    return os.path.join(ROOT, 'target', 'release')


def fresh(path):
    shutil.rmtree(path, ignore_errors=True)
    os.makedirs(path)
    return path


def docs_into(dest):
    """The documents every package carries, with the texts of the licenses
    of the fonts and icons inside the program (in `licenses/`)."""
    for f in ['README.md', 'LICENSE', 'NOTICE']:
        shutil.copy2(os.path.join(ROOT, f), dest)
    lic = os.path.join(dest, 'licenses')
    os.makedirs(lic, exist_ok=True)
    for d, keep in [('assets/licenses', lambda n: True),
                    ('assets/fonts', lambda n: n.startswith('OFL-'))]:
        for n in sorted(os.listdir(os.path.join(ROOT, d))):
            if keep(n):
                shutil.copy2(os.path.join(ROOT, d, n), lic)


def linux_tree(bins):
    """D-2: the files as installed, under dist/linux-root."""
    root = fresh(os.path.join(DIST, 'linux-root'))
    opt = os.path.join(root, 'opt', 'pixtorium')
    os.makedirs(opt)
    for b in ['pixtorium', 'pixtorium-mcp']:
        shutil.copy2(os.path.join(bins, b), opt)
        os.chmod(os.path.join(opt, b), 0o755)
    docs_into(opt)
    fetch_llama('linux-x64', os.path.join(opt, 'llama'))
    fetch_sd('linux-x64', os.path.join(opt, 'sd'))
    usr_bin = os.path.join(root, 'usr', 'bin')
    os.makedirs(usr_bin)
    for b in ['pixtorium', 'pixtorium-mcp']:
        os.symlink(f'/opt/pixtorium/{b}', os.path.join(usr_bin, b))
    apps = os.path.join(root, 'usr', 'share', 'applications')
    os.makedirs(apps)
    with open(os.path.join(apps, 'pixtorium.desktop'), 'w') as f:
        f.write('[Desktop Entry]\nType=Application\nName=Pixtorium\n'
                f'GenericName=Image editor\nComment={SUMMARY}\n'
                'Exec=pixtorium %F\nIcon=pixtorium\nTerminal=false\n'
                'Categories=Graphics;RasterGraphics;Photography;\n'
                f'MimeType={";".join(MIME)};\nStartupWMClass=pixtorium\n')
    for size in [16, 32, 64, 128, 256, 512]:
        d = os.path.join(root, 'usr', 'share', 'icons', 'hicolor', f'{size}x{size}', 'apps')
        os.makedirs(d)
        shutil.copy2(os.path.join(ROOT, 'assets', 'appicon', f'icon_{size}.png'),
                     os.path.join(d, 'pixtorium.png'))
    return root


def installed_kb(root):
    total = 0
    for d, _, files in os.walk(root):
        for f in files:
            p = os.path.join(d, f)
            if not os.path.islink(p):
                total += os.path.getsize(p)
    return total // 1024


def deb(args):
    root = linux_tree(bins_dir(args))
    meta = os.path.join(root, 'DEBIAN')
    os.makedirs(meta)
    with open(os.path.join(meta, 'control'), 'w') as f:
        f.write(f'Package: pixtorium\nVersion: {version()}\nArchitecture: amd64\n'
                'Maintainer: Igor Plotnikov <gazillion101@users.noreply.github.com>\n'
                f'Installed-Size: {installed_kb(root)}\n'
                'Depends: libc6 (>= 2.28), libgcc-s1 | libgcc1, libstdc++6, libvulkan1, libgomp1,\n'
                # AS-112: the microphone; 24.04 renamed it.
                ' libasound2 | libasound2t64\n'
                # llama-server's (the built-in model); 24.04 renamed it.
                'Recommends: libssl3 | libssl3t64, xdg-desktop-portal\n'
                'Section: graphics\nPriority: optional\nHomepage: https://pixtorium.com\n'
                f'Description: {SUMMARY}\n {DESCRIPTION}\n')
    out = os.path.join(DIST, f'pixtorium_{version()}_amd64.deb')
    run('dpkg-deb', '--root-owner-group', '-Zxz', '--build', root, out)
    print(out)
    return out


def rpm(args):
    root = linux_tree(bins_dir(args))
    top = fresh(os.path.join(DIST, 'rpmbuild'))
    spec = os.path.join(top, 'pixtorium.spec')
    with open(spec, 'w') as f:
        f.write(f'''Name: pixtorium
Version: {version()}
Release: 1
Summary: {SUMMARY}
License: Apache-2.0
URL: https://pixtorium.com
BuildArch: x86_64
AutoReqProv: yes
# llama-server's libraries are private to it, and its needs (glibc 2.34,
# GCC 12's libstdc++) are not the editor's: where they are missing only
# the built-in model does not start (D-2).
%global __provides_exclude_from ^/opt/pixtorium/.*$
%global __requires_exclude_from ^/opt/pixtorium/(llama|sd)/.*$
%global __requires_exclude ^lib(llama|ggml|mtmd|common).*$
%global _binary_payload w9.xzdio
# llama-server's (the built-in model); OpenSSL 3 only recommended, so the
# editor installs on RHEL 8 too.
Requires: libgomp
Recommends: openssl-libs >= 3
%global debug_package %{{nil}}
%global __os_install_post %{{nil}}

%description
{DESCRIPTION}

%install
cp -a {root}/. %{{buildroot}}/

%files
/opt/pixtorium
/usr/bin/pixtorium
/usr/bin/pixtorium-mcp
/usr/share/applications/pixtorium.desktop
/usr/share/icons/hicolor/*/apps/pixtorium.png
''')
    run('rpmbuild', '-bb', '--define', f'_topdir {top}', spec)
    built = os.path.join(top, 'RPMS', 'x86_64', f'pixtorium-{version()}-1.x86_64.rpm')
    out = os.path.join(DIST, os.path.basename(built))
    shutil.copy2(built, out)
    print(out)
    return out


def sign(system, *files):
    """D-22: scripts/sign.sh, unless PIXTORIUM_SIGN=0 or that system's secrets
    or tools are not in place (then the files stay unsigned, and it says why)."""
    if os.environ.get('PIXTORIUM_SIGN') == '0':
        print('not signing (PIXTORIUM_SIGN=0)')
        return
    script = os.path.join(ROOT, 'scripts', 'sign.sh')
    r = subprocess.run([script, 'ready', system], stderr=subprocess.PIPE, text=True)
    if r.returncode:
        print(f'not signing {system}: {r.stderr.strip()}')
        return
    run(script, system, *files)


def windows(args):
    arch = args[0]
    assert arch in ('x64', 'arm64'), 'windows x64|arm64 --bins DIR'
    bins = bins_dir(args)
    stage = fresh(os.path.join(DIST, f'windows-{arch}'))
    for b in ['pixtorium.exe', 'pixtorium-mcp.exe']:
        shutil.copy2(os.path.join(bins, b), stage)
    sign('windows', *[os.path.join(stage, b) for b in ['pixtorium.exe', 'pixtorium-mcp.exe']])
    docs_into(stage)
    fetch_llama(f'windows-{arch}', os.path.join(stage, 'llama'))
    fetch_sd(f'windows-{arch}', os.path.join(stage, 'sd'))
    out = os.path.join(DIST, f'pixtorium-{version()}-windows-{arch}-setup.exe')
    run('makensis', '-V2', f'-DVERSION={version()}', f'-DARCH={arch}', f'-DSTAGE={stage}',
        f'-DOUT={out}', f'-DICON={os.path.join(ROOT, "assets", "appicon", "pixtorium.ico")}',
        os.path.join(ROOT, 'packaging', 'windows', 'pixtorium.nsi'))
    sign('windows', out)
    print(out)
    return out


def macho_min_os(path):
    """The oldest macOS a Mach-O file says it runs on, as (major, minor,
    patch); None for a file that is not Mach-O. A universal file answers
    with the newest of its parts."""
    import struct
    with open(path, 'rb') as f:
        data = f.read()

    def one(at):
        if data[at:at + 4] != b'\xcf\xfa\xed\xfe':  # 64-bit, little-endian
            return None
        ncmds = struct.unpack_from('<I', data, at + 16)[0]
        pos, found = at + 32, None
        for _ in range(ncmds):
            cmd, size = struct.unpack_from('<II', data, pos)
            v = None
            if cmd == 0x32:    # LC_BUILD_VERSION: platform, minos
                v = struct.unpack_from('<I', data, pos + 12)[0]
            elif cmd == 0x24:  # LC_VERSION_MIN_MACOSX: version
                v = struct.unpack_from('<I', data, pos + 8)[0]
            if v is not None:
                found = max(found or (0, 0, 0), (v >> 16, (v >> 8) & 255, v & 255))
            pos += size
        return found

    if data[:4] == b'\xca\xfe\xba\xbe':  # universal: big-endian table of parts
        n = struct.unpack_from('>I', data, 4)[0]
        parts = [one(struct.unpack_from('>I', data, 8 + 20 * i + 8)[0]) for i in range(n)]
        parts = [p for p in parts if p]
        return max(parts) if parts else None
    return one(0)


def bundle_min_os(app, floor='12.0'):
    """D-4: the macOS the app asks for is the newest any program or library
    in it needs, so an older macOS refuses the app plainly instead of
    starting it with a model server that cannot run. Never below `floor`."""
    need = tuple(int(n) for n in floor.split('.')) + (0,)
    for base, _dirs, files in os.walk(app):
        for name in files:
            path = os.path.join(base, name)
            if os.path.islink(path):
                continue
            v = macho_min_os(path)
            if v and v > need:
                need = v
    return '.'.join(str(n) for n in (need if need[2] else need[:2]))


def macos(args):
    arch = args[0]
    assert arch in ('arm64', 'x64'), 'macos arm64|x64'
    target = {'arm64': 'aarch64-apple-darwin', 'x64': 'x86_64-apple-darwin'}[arch]
    if '--bins' in args:
        bins = bins_dir(args)
    else:
        run('cargo', 'build', '--release', '--bins', '--target', target, cwd=ROOT)
        bins = os.path.join(ROOT, 'target', target, 'release')
    stage = fresh(os.path.join(DIST, f'macos-{arch}'))
    app = os.path.join(stage, 'Pixtorium.app', 'Contents')
    os.makedirs(os.path.join(app, 'MacOS'))
    os.makedirs(os.path.join(app, 'Resources'))
    for b in ['pixtorium', 'pixtorium-mcp']:
        shutil.copy2(os.path.join(bins, b), os.path.join(app, 'MacOS'))
    # The icon, from the PNGs.
    iconset = os.path.join(stage, 'pixtorium.iconset')
    os.makedirs(iconset)
    for size in [16, 32, 128, 256, 512]:
        shutil.copy2(os.path.join(ROOT, 'assets', 'appicon', f'icon_{size}.png'),
                     os.path.join(iconset, f'icon_{size}x{size}.png'))
        if size * 2 in (32, 64, 256, 512, 1024):
            shutil.copy2(os.path.join(ROOT, 'assets', 'appicon', f'icon_{size * 2}.png'),
                         os.path.join(iconset, f'icon_{size}x{size}@2x.png'))
    run('iconutil', '-c', 'icns', iconset, '-o', os.path.join(app, 'Resources', 'pixtorium.icns'))
    shutil.rmtree(iconset)
    fetch_llama(f'macos-{arch}', os.path.join(app, 'Resources', 'llama'))
    fetch_sd(f'macos-{arch}', os.path.join(app, 'Resources', 'sd'))
    docs_into(os.path.join(app, 'Resources'))
    import plistlib
    plist = {
        'CFBundleName': 'Pixtorium', 'CFBundleDisplayName': 'Pixtorium',
        'CFBundleIdentifier': 'ai.yovico.pixtorium', 'CFBundleExecutable': 'pixtorium',
        'CFBundleShortVersionString': version(), 'CFBundleVersion': version(),
        'CFBundleIconFile': 'pixtorium', 'CFBundlePackageType': 'APPL',
        'LSMinimumSystemVersion': bundle_min_os(os.path.dirname(app)),
        'NSHighResolutionCapable': True,
        'LSApplicationCategoryType': 'public.app-category.photography',
        # AS-112: macOS asks before the microphone opens, with these words.
        'NSMicrophoneUsageDescription': 'Pixtorium listens only while you speak to its assistant; '
                                        'your voice is turned into words on this Mac and never leaves it.',
        'CFBundleDocumentTypes': [{'CFBundleTypeRole': 'Editor', 'LSItemContentTypes': [
            'public.png', 'public.jpeg', 'public.tiff', 'public.heic', 'org.webmproject.webp',
            'com.adobe.photoshop-image', 'com.microsoft.bmp', 'com.compuserve.gif']}],
    }
    with open(os.path.join(app, 'Info.plist'), 'wb') as f:
        plistlib.dump(plist, f)
    # D-4: an ad-hoc signature over everything, last (any change after it
    # would make macOS call the app damaged).
    run('codesign', '--force', '--deep', '--sign', '-', os.path.join(stage, 'Pixtorium.app'))
    run('codesign', '--verify', '--deep', '--strict', os.path.join(stage, 'Pixtorium.app'))
    os.symlink('/Applications', os.path.join(stage, 'Applications'))
    out = os.path.join(DIST, f'pixtorium-{version()}-macos-{arch}.dmg')
    if os.path.exists(out):
        os.remove(out)
    run('hdiutil', 'create', '-volname', 'Pixtorium', '-srcfolder', stage, '-ov',
        '-format', 'UDZO', out)
    print(out)
    return out


def linux(args):
    bins = bins_dir(args)
    name = f'pixtorium-{version()}-linux-x64'
    out = fresh(os.path.join(DIST, name))
    for b in ['pixtorium', 'pixtorium-mcp']:
        shutil.copy2(os.path.join(bins, b), out)
    docs_into(out)
    fetch_llama('linux-x64', os.path.join(out, 'llama'))
    fetch_sd('linux-x64', os.path.join(out, 'sd'))
    archive = os.path.join(DIST, name + '.tar.gz')
    with tarfile.open(archive, 'w:gz') as t:
        t.add(out, arcname=name)
    print(archive)
    return archive


def appimage(args):
    """D-16: one file that runs on any x86-64 Linux with glibc 2.28 or newer:
    the files of the .deb under usr/lib/pixtorium (llama/ beside the editor,
    where it looks), the menu entry and icons for the desktop integration."""
    root = linux_tree(bins_dir(args))
    app = fresh(os.path.join(DIST, 'AppDir'))
    lib = os.path.join(app, 'usr', 'lib')
    os.makedirs(lib)
    shutil.move(os.path.join(root, 'opt', 'pixtorium'), os.path.join(lib, 'pixtorium'))
    shutil.copytree(os.path.join(root, 'usr', 'share'), os.path.join(app, 'usr', 'share'))
    desktop = os.path.join(app, 'usr', 'share', 'applications', 'pixtorium.desktop')
    shutil.copy2(desktop, app)
    shutil.copy2(os.path.join(ROOT, 'assets', 'appicon', 'icon_256.png'),
                 os.path.join(app, 'pixtorium.png'))
    os.symlink('pixtorium.png', os.path.join(app, '.DirIcon'))
    with open(os.path.join(app, 'AppRun'), 'w') as f:
        f.write('#!/bin/sh\nhere=$(dirname "$(readlink -f "$0")")\n'
                'exec "$here/usr/lib/pixtorium/pixtorium" "$@"\n')
    os.chmod(os.path.join(app, 'AppRun'), 0o755)
    tool = os.path.join(DIST, 'cache', 'appimagetool-x86_64.AppImage')
    if not os.path.exists(tool):
        print('fetching', APPIMAGETOOL)
        os.makedirs(os.path.dirname(tool), exist_ok=True)
        with open(tool, 'wb') as f:
            f.write(urllib.request.urlopen(APPIMAGETOOL, timeout=600).read())
    with open(tool, 'rb') as f:
        got = hashlib.sha256(f.read()).hexdigest()
    if got != APPIMAGETOOL_SHA256:
        sys.exit(f'{tool}: sha256 {got} is not the pinned {APPIMAGETOOL_SHA256}')
    os.chmod(tool, 0o755)
    out = os.path.join(DIST, f'pixtorium-{version()}-x86_64.AppImage')
    run(tool, '--appimage-extract-and-run', '--no-appstream', app, out,
        env=dict(os.environ, ARCH='x86_64'))
    print(out)
    return out


def dev(_args):
    """The built-in model's server beside a development build
    (target/release/llama and target/debug/llama), where the program looks
    for it first: `cargo run` then has the assistant a package has."""
    arm = platform.machine().lower() in ('arm64', 'aarch64')
    if platform.system() == 'Darwin':
        # Python itself may be an Intel program on an Apple-silicon Mac.
        arm = subprocess.run(['sysctl', '-n', 'hw.optional.arm64'],
                             capture_output=True, text=True).stdout.strip() == '1'
    arch = 'arm64' if arm else 'x64'
    which = {'Linux': 'linux-x64', 'Darwin': f'macos-{arch}', 'Windows': f'windows-{arch}'}[platform.system()]
    for profile in ('release', 'debug'):
        dest = os.path.join(ROOT, 'target', profile, 'llama')
        fetch_llama(which, dest)
        print(dest)


if __name__ == '__main__':
    target = sys.argv[1] if len(sys.argv) > 1 else {'Linux': 'deb', 'Darwin': 'macos', 'Windows': 'windows'}[platform.system()]
    {'deb': deb, 'rpm': rpm, 'windows': windows, 'macos': macos, 'linux': linux, 'appimage': appimage,
     'dev': dev}[target](sys.argv[2:])
