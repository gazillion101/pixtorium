#!/usr/bin/env python3
"""Every message of the app is translated in every language (the release rule).
Exit 1 and list what is missing otherwise. scripts/release.sh runs it."""

import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import i18n_extract as x  # noqa: E402


def missing():
    out = {}
    for tag in x.LANGS:
        with open(os.path.join(x.LOCALES, f"{tag}.po"), encoding="utf-8") as fh:
            entries = x.parse_po(fh.read())
        out[tag] = [e["id"] for e in entries
                    if e["id"] and not e["obsolete"]
                    and not all(s.strip() for s in e["strs"].values())]
    return {t: m for t, m in out.items() if m}


if __name__ == "__main__":
    gaps = missing()
    for tag, ids in gaps.items():
        print(f"{tag}.po: {len(ids)} untranslated, e.g. {ids[0]!r}")
    if gaps:
        sys.exit("A release needs every message translated in every language (CLAUDE.md).")
