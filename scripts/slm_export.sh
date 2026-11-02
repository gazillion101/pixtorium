#!/usr/bin/env bash
# The tuned model as the file the app would ship: merged bf16 weights (from
# scripts/slm_tune.py) -> GGUF f16 -> Q4_K_M (docs/design/assistant-small-model.md, 7).
#
#   scripts/slm_export.sh MERGED_DIR OUT.gguf
#
# Needs a llama.cpp checkout (LLAMA_SRC, with gguf-py), the Python of the
# tuning environment (PY) and llama-quantize (QUANTIZE).
set -euo pipefail
merged=${1:?merged model folder}
out=${2:?output .gguf}
: "${LLAMA_SRC:?a llama.cpp checkout}"
: "${QUANTIZE:=$HOME/.local/share/pixtorium/llama/llama-quantize}"
: "${PY:=python3}"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
PYTHONPATH="$LLAMA_SRC/gguf-py" "$PY" "$LLAMA_SRC/convert_hf_to_gguf.py" "$merged" --outfile "$tmp/f16.gguf" --outtype f16
LD_LIBRARY_PATH="$(dirname "$QUANTIZE")" "$QUANTIZE" "$tmp/f16.gguf" "$out" Q4_K_M
ls -l "$out"
