# Pixtorium. The Agda spec (spec/) compiles to the oracle that the
# conformance tests ask (the agda-guardrails spec-oracle skill).
# Run inside `nix develop` (Agda 2.8 + stdlib, GHC), or prefix with it:
#   nix develop --command make spec-check

.PHONY: typecheck oracle spec-check test

AGDA ?= agda
SAFE_MODULES := Selection History Panel Layers Assistant Oracle Crx

# Every rule module is checked under --safe on its own; Main.agda (the IO
# boundary, one FFI call) is checked last without it.
typecheck:
	cd spec && for m in $(SAFE_MODULES); do $(AGDA) --safe $$m.agda || exit 1; done
	cd spec && $(AGDA) Main.agda

oracle: typecheck
	cd spec && $(AGDA) --compile --compile-dir=build Main.agda
	@# A change that compiles to the same program (a comment) leaves the old
	@# file in place; stamp it, so the tests see an oracle as new as the spec.
	touch spec/build/Main

# The conformance tests refuse to skip here: the oracle must exist.
spec-check: oracle
	PIXTORIUM_REQUIRE_ORACLE=1 cargo test --lib spec_conformance

test:
	cargo test
