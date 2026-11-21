#!/usr/bin/env python3
"""Whether the gate runs the spec check: the changed files (one per line on
stdin) touch the Agda spec, its build, or code the oracle checks.

  git diff --name-only main | python3 scripts/gate_spec.py && echo spec

Exits 0 when the check is needed, 1 when not. The oracle builds in about
two minutes and under 1 GB from clean (measured 2026-11-20), so it runs
whenever these change rather than only when asked.
"""
import re
import sys

# The spec, how it is built, and the code src/ui/spec_conformance.rs holds
# to it: the engine's document and History, the layers, selection
# combining, the app's own document and marquee, the panel's steps, the
# assistant's request loop.
SPEC_PATHS = re.compile(
    r'^(spec/.*\.agda|Makefile|flake\.(nix|lock)'
    r'|src/engine/(mod|workspace|layers)\.rs'
    r'|src/selection\.rs'
    r'|src/ui/(doc|marquee|shell|spec_conformance)\.rs'
    r'|src/assistant/(mod|policy)\.rs)$')


def needs_spec(paths):
    return any(SPEC_PATHS.match(p.strip()) for p in paths if p.strip())


if __name__ == '__main__':
    sys.exit(0 if needs_spec(sys.stdin.read().splitlines()) else 1)
