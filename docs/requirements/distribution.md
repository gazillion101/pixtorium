# Desktop installers and downloads

Status: **in progress** (product owner, 2026-10-21: "prepare installers
for ubuntu/debian, rpm, windows amd64 and ARM, mac and make them
downloadable. In the About mention that this is pre alpha"). Outside the
formal spec.

## What there is

- **D-1** Installers for Linux (a `.deb` for Ubuntu and Debian, an `.rpm`
  for Fedora, RHEL and openSUSE; x86-64), Windows (x64 and ARM64) and
  macOS (Apple Silicon). Each holds the editor, `pixtorium-mcp`
  (the agents' connection, AC-*) and llama.cpp's `llama-server` for the
  built-in model (the Vulkan build on Linux and Windows, Metal on macOS).
  Models are not included: the app downloads them when first used.
- **D-2** Linux: installs to `/opt/pixtorium`, with `pixtorium` and
  `pixtorium-mcp` on the PATH (`/usr/bin`), a menu entry and the icon in
  each size. Built in the manylinux 2.28 image (glibc 2.28, the newer C++
  library linked in), so it runs on the distributions still supported
  (Ubuntu 20.04, Debian 11, RHEL 8 and later). The bundled llama-server
  (llama.cpp's own build) needs glibc 2.34 and GCC 12's C++ library
  (Ubuntu 22.04, Debian 12, Fedora 37 or later); elsewhere only the built-in
  model does not start, and the assistant can use Ollama or a key. The
  packages do not require what llama-server needs, so they install there.
- **D-3** Windows: one installer per architecture
  (`pixtorium-VERSION-windows-x64-setup.exe`, `…-arm64-setup.exe`) that
  installs for the current user (no administrator), adds a Start menu
  entry (and a desktop one if asked) and an uninstaller listed in
  Settings › Apps.
- **D-4** macOS: a disk image for Apple Silicon
  (`pixtorium-VERSION-macos-arm64.dmg`; not yet for Intel Macs: the
  on-device models' runtime, onnxruntime through ort, has no prebuilt build
  for them) with Pixtorium.app and
  a link to Applications. The app and everything in it carries an ad-hoc
  signature, so macOS opens it once allowed (it is not "damaged").
- **D-5** Not signed or notarized yet: the download page says so and what
  to do. Windows: SmartScreen's "Windows protected your PC", then *More
  info › Run anyway*. macOS: open it once, then System Settings › Privacy &
  Security › *Open Anyway*. Linux: nothing.
- **D-14** The licenses of what is inside the program ask that their texts
  travel with it: every package (the `.deb` and `.rpm` under
  `/opt/pixtorium`, the Windows installer's folder, the macOS bundle's
  Resources) has a `licenses/` folder with the texts of the Noto Sans (SIL
  Open Font License 1.1), Noto Emoji, Ubuntu (Ubuntu Font Licence 1.0),
  Hack, emoji-icon-font and Phosphor Icons licenses, beside `LICENSE` and
  `NOTICE`; the web editor's are under `https://pixtorium.com/licenses/`.
  A test checks that every file `NOTICE` points to is in the source and is
  put in a package.
- **D-6** The About box says it is in open beta (renamed from pre-alpha,
  owner, 2026-10-22): "Open beta: expect rough
  edges, and keep copies of pictures that matter".

## Versions

- **D-10** Versions are `0.MINOR.PATCH` while in beta: a release with
  new features raises MINOR, one with fixes only PATCH. The version is
  Cargo.toml's, shown in the About box and in the installers' names. A
  release is cut by `scripts/release.sh X.Y.Z`: the version, a commit
  "Pixtorium X.Y.Z" and the tag vX.Y.Z, the release workflow on that tag,
  the packages (D-1), the downloads list and a site deploy.
- **D-11** `CHANGELOG.md` has an entry per release, written for people
  ("## X.Y.Z — DATE", a line, then items); the download page shows the
  current version's as "What's new". The release refuses an entry that is
  missing or names an old engine or the predecessor (W-5).
- **D-12** Each release's installers stay under `downloads/` (old links
  keep working); the download page lists the current one.

- **D-13** Release notes: `https://pixtorium.com/release-notes/` lists
  every version's entry, newest first (linked from the download page and
  the footer); in the app, Help › Release notes… shows the notes built into
  that version. They never open by themselves (owner, 2026-10-21: not on a
  reload, not after an update).

## Where

- **D-7** `https://pixtorium.com/download/` lists each installer with its
  system, size and SHA-256, and the notes of D-5. The landing page's
  "coming soon" line links there instead.
- **D-8** The files live under `downloads/` on the site, uploaded by
  `scripts/publish_downloads.sh`; a site deploy (W-10) never deletes them.
- **D-9** Built by hand, not on every push (CI minutes cost money): Linux
  here (`scripts/package.py deb`, `rpm`), Windows and macOS by the
  `release` workflow, started by hand (Actions › release › Run workflow).
- **D-15** CI is meant to be green, so that red means a regression: the
  tools it installs are pinned (the Rust toolchain, `trunk` at the version
  used here, the `ubuntu-24.04` runner image), tests do not depend on a
  machine having the on-device models downloaded or on one platform's
  decoder, and the spec job (an oracle build too big for a hosted runner,
  #480) runs only when started by hand while `make spec-check` runs locally.

## Package channels

Owner, 2026-10-26: "let's focus on linux and package channels". Every
channel installs the release the download page lists (D-7) and says so by
the same checksums; none costs money (no paid listing, no hosting beyond the
site's bucket).

- **D-16** Linux repositories at `https://pixtorium.com/downloads/apt/`
  (`deb [signed-by=/etc/apt/keyrings/pixtorium.gpg] https://pixtorium.com/downloads/apt stable main`)
  and `https://pixtorium.com/downloads/rpm/` (`pixtorium.repo`), so
  `apt install pixtorium` and `dnf install pixtorium` install and later
  update the editor. Both are signed with a key made for this only
  (the repository metadata, and in the rpm repository the package too),
  whose public half is `pixtorium.gpg` / `pixtorium.asc` beside them. They
  hold the current version; older installers stay under `downloads/` (D-12).
  `scripts/repos.py apt|rpm` makes them, `scripts/publish_repos.sh`
  uploads them; a test checks the apt metadata against the key. The
  site's routing function (`deploy/router.js`) serves everything under
  `/downloads/` as it is: apt asks for `InRelease` and `Packages`, which
  have no extension and would be taken for pages.
- **D-17** Arch Linux: the AUR package `pixtorium-bin` unpacks the `.deb`
  (same files, same checks as D-2) after checking its SHA-256 from the
  download list; `scripts/repos.py aur` writes `PKGBUILD` and `.SRCINFO`.
- **D-21** Arch Linux, our own repository (owner, 2026-10-26, when the AUR
  was not taking new accounts): `https://pixtorium.com/downloads/arch/$arch`,
  signed like the others (each package has a `.sig`; the key is
  `pixtorium.asc` beside it and its fingerprint is in
  `deploy/signing-key.txt`). A person trusts the key, adds the repository
  and runs `pacman -Sy pixtorium`, which the download page shows; the
  package is `pixtorium`, the same files as D-17's, made by
  `scripts/repos.py arch` in an Arch container and published by
  `scripts/publish_repos.sh` with the others.
- **D-18** macOS: a Homebrew tap, `brew install --cask gazillion101/tap/pixtorium`
  (repository `gazillion101/homebrew-tap`, `Casks/pixtorium.rb` written by
  `scripts/repos.py cask` from the download list). The cask installs the
  app, puts `pixtorium-mcp` on the PATH and clears the quarantine mark, as
  the app is ad-hoc signed (D-4). The official cask list wants a notarized
  app (D-5), so the tap is the way until then.
- **D-19** Linux, any distribution: an AppImage,
  `pixtorium-VERSION-x86_64.AppImage` (`scripts/package.py appimage`),
  built from the same files as the `.deb` with the editor and `llama/`
  side by side; the tool that makes it is pinned by checksum. (Written, not
  yet run: the first build waits for the owner's go-ahead to run the
  downloaded tool.)
- **D-20** A release updates every channel: `scripts/release.sh` runs
  `scripts/publish_repos.sh`, after the downloads are published, so a tag
  never leaves a repository on the old version.
