#!/usr/bin/env bash
# One resumable run of the small-model spike (docs/design/assistant-small-model.md,
# sections 8 and 12 to 15): the teacher records traces through the real editor,
# the verified ones become training data, each base model is tuned, exported
# and judged on the held-out tasks and the 22-case benchmark, and its speed is
# measured on four threads without the card.
#
#   scripts/slm_overnight.sh            # run, or go on where a stopped run left off
#   DRY=1 scripts/slm_overnight.sh      # say what it would do and check the preconditions
#
# Everything is under $RUN (default ~/work/pixtorium/slm/run-DATE): a stage that has its
# `stage-NAME.done` file is skipped, so running the same command again after a
# stop continues. The card is needed whole (the teacher takes about 15 GB and
# training about 20 GB, one after the other), so it refuses to start while any
# other model is loaded in Ollama; and it runs inside a memory limit so a
# mistake ends this run and not the login session.
#
# Settings (environment): RUN, TEACHER (an Ollama model with tool calls),
# BASES (Hugging Face names, space separated), TRAIN_TASKS, HELDOUT_TASKS,
# EPOCHS, COLLECT_HOURS; CATALOG (list_operations' answer, saved as JSON: a
# training family for every operation, CATALOG_LANGS languages each), RETRY=1
# (the teacher tries once more the tasks it failed), SEED (an earlier run
# folder whose requests, runs and traces this one starts from: only new tasks
# are collected, and the held-out set stays the same).
#
# A hosted teacher instead of Ollama: TEACHER_API (its OpenAI-compatible root,
# e.g. https://api.deepseek.com/v1), TEACHER (its model name), the key in
# DEEPSEEK_API_KEY (or .env), TEACHER_CAP (USD, kept across stops in
# $RUN/spent.txt), TEACHER_PRICES ("input cached output" per million tokens),
# TEACHER_EXTRA (JSON added to each request). It leaves the card free, so the
# collecting can run beside other card work; with BASES="" the run stops after
# the training file, and a second run with the bases does the rest.
#
# SHORT=1: the model is trained on, and judged with, the short prompt
# (AS-107, `pixtorium --assistant-prompt`). EXTRA_SFT:
# training files to add (space separated), such as a constructed corpus
# (scripts/slm_scripted_collect.sh).
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT=$PWD
SLM=${SLM:-$HOME/work/pixtorium/slm}
RUN=${RUN:-$SLM/run-$(date +%F)}
TEACHER=${TEACHER:-qwen3.8:27b}  # Apache-2.0: its outputs may train another model
BASES=${BASES-"Qwen/Qwen3.5-0.8B"}
TRAIN_TASKS=${TRAIN_TASKS:-400}
HELDOUT_TASKS=${HELDOUT_TASKS:-150}
EPOCHS=${EPOCHS:-3}
COLLECT_HOURS=${COLLECT_HOURS:-4}
CATALOG=${CATALOG:-}
CATALOG_LANGS=${CATALOG_LANGS:-4}
RETRY=${RETRY:-}
SEED=${SEED:-}
TEACHER_API=${TEACHER_API:-}
TEACHER_CAP=${TEACHER_CAP:-4}
TEACHER_PRICES=${TEACHER_PRICES:-"0.30 0.006 1.20"}
TEACHER_EXTRA=${TEACHER_EXTRA:-}
SHORT=${SHORT:-}
EXTRA_SFT=${EXTRA_SFT:-}
if [ -n "$TEACHER_API" ] && [ -z "${DEEPSEEK_API_KEY:-}" ] && [ -f .env ]; then
  DEEPSEEK_API_KEY=$(sed -n 's/^DEEPSEEK_API_KEY=//p' .env | tr -d '"'"'"' ')
fi
PY=$SLM/venv/bin/python
LLAMA_BIN=${LLAMA_BIN:-$HOME/.local/share/pixtorium/llama}
PROXY_PORT=8094
EVAL_PORT=8093
DRY=${DRY:-}

say() { echo "[$(date +%H:%M:%S)] $*"; }
done_() { [ -f "$RUN/stage-$1.done" ]; }
mark() { : >"$RUN/stage-$1.done"; }

# A memory limit of its own (the session was lost once to a build that ran away).
if [ -z "${SLM_IN_SCOPE:-}" ] && command -v systemd-run >/dev/null 2>&1 \
   && systemd-run --user --scope --quiet true 2>/dev/null; then
  export SLM_IN_SCOPE=1
  exec systemd-run --user --scope --quiet --collect \
    -p MemoryHigh=30G -p MemoryMax=38G -p MemorySwapMax=4G bash "$0" "$@"
fi

mkdir -p "$RUN"
exec > >(tee -a "$RUN/log.txt") 2>&1
say "run folder: $RUN"
if [ -n "$SEED" ] && [ ! -e "$RUN/tasks.cache" ] && [ -z "$DRY" ]; then
  say "starting from $SEED"
  cp -r "$SEED/tasks.cache" "$RUN/"
  mkdir -p "$RUN/collect"
  cp "$SEED/collect/results.jsonl" "$RUN/collect/"
  cp "$SEED/traces.jsonl" "$RUN/"
fi

# ---- preconditions ---------------------------------------------------------
fail=0
check() { if ! eval "$2"; then echo "  NOT READY: $1"; fail=1; else echo "  ok: $1"; fi; }
say "checking"
check "the tuning environment (torch with the card)" \
  "$PY -c 'import torch,transformers,peft; assert torch.cuda.is_available()' 2>/dev/null"
check "llama.cpp's converter" "[ -f $SLM/llama.cpp-src/convert_hf_to_gguf.py ]"
check "llama-quantize and llama-server" "[ -x $LLAMA_BIN/llama-quantize ] && [ -x $LLAMA_BIN/llama-server ]"
for b in $BASES; do
  check "base model $b downloaded" "[ -f $SLM/models/$(basename "$b")/config.json ]"
done
if [ -n "$TEACHER_API" ]; then
  check "the hosted teacher's key" "[ -n '${DEEPSEEK_API_KEY:+set}' ]"
else
  check "Ollama answers and has the teacher" "ollama list 2>/dev/null | grep -q '^${TEACHER}'"
fi
if [ -z "$TEACHER_API" ] || [ -n "$BASES" ]; then
  loaded=$(ollama ps 2>/dev/null | tail -n +2 | awk '{print $1}' | grep -v '^slm-teacher' || true)
  check "no other Ollama model is loaded (found: ${loaded:-none})" "[ -z '$loaded' ]"
  free_mib=$(nvidia-smi --query-gpu=memory.free --format=csv,noheader,nounits | head -1)
  check "the card has 20 GB free (has $free_mib MiB)" "[ ${free_mib:-0} -ge 20000 ]"
fi
avail_gb=$(awk '/MemAvailable/ {printf "%d", $2/1048576}' /proc/meminfo)
check "30 GB of memory available (has $avail_gb GB)" "[ ${avail_gb:-0} -ge 30 ]"
disk_gb=$(df -BG --output=avail "$SLM" | tail -1 | tr -dc 0-9)
check "25 GB of disk (has $disk_gb GB)" "[ ${disk_gb:-0} -ge 25 ]"
if [ $fail != 0 ]; then say "not ready: see above"; [ -n "$DRY" ] && exit 0; exit 1; fi
if [ -n "$DRY" ]; then
  say "ready. Would run: ${SEED:+from $SEED, }tasks${CATALOG:+ (and every catalog operation)} ($TRAIN_TASKS train, $HELDOUT_TASKS held out), collect with $TEACHER (up to ${COLLECT_HOURS} h), sft, then for each of: $BASES: tune ($EPOCHS epochs), export, eval, speed."
  exit 0
fi

# ---- 1: the tasks ----------------------------------------------------------
if ! done_ tasks; then
  say "tasks"
  if [ -n "$TEACHER_API" ]; then
    export DEEPSEEK_API_KEY TASKS_MODEL=$TEACHER
  else
    printf 'FROM %s\nPARAMETER num_ctx 16384\n' "$TEACHER" >"$RUN/Modelfile"
    ollama create slm-teacher -f "$RUN/Modelfile" >/dev/null
    export TASKS_URL=http://127.0.0.1:11434/v1 TASKS_MODEL=slm-teacher
  fi
  python3 scripts/slm_make_tasks.py "$RUN/tasks.json" --train "$TRAIN_TASKS" --heldout "$HELDOUT_TASKS" \
      ${CATALOG:+--catalog "$CATALOG" --catalog-langs "$CATALOG_LANGS"}
  mark tasks
fi

# ---- 2: the teacher's traces ----------------------------------------------
STUDENT_OF=slm-teacher  # the model name the editor asks the proxy for
teacher_up() {
  if [ -n "$TEACHER_API" ]; then
    STUDENT_OF=$TEACHER
    read -r p_in p_hit p_out <<<"$TEACHER_PRICES"
    say "teacher $TEACHER at $TEACHER_API (cap $TEACHER_CAP USD); recording proxy on $PROXY_PORT"
    TRACE_UPSTREAM=$TEACHER_API TRACE_KEY=$DEEPSEEK_API_KEY TRACE_OUT="$RUN/traces.jsonl" \
      TRACE_CAP_USD=$TEACHER_CAP TRACE_SPENT="$RUN/spent.txt" TRACE_EXTRA=$TEACHER_EXTRA \
      TRACE_PRICE_IN=$p_in TRACE_PRICE_CACHED=$p_hit TRACE_PRICE_OUT=$p_out \
      python3 scripts/trace_proxy.py "$PROXY_PORT" >>"$RUN/proxy.log" 2>&1 &
  else
    say "teacher $TEACHER: a copy with a 16k window (the editor's prompt is 11k tokens)"
    printf 'FROM %s\nPARAMETER num_ctx 16384\n' "$TEACHER" >"$RUN/Modelfile"
    ollama create slm-teacher -f "$RUN/Modelfile" >/dev/null
    say "recording proxy on $PROXY_PORT"
    TRACE_UPSTREAM=http://127.0.0.1:11434/v1 TRACE_KEY=none TRACE_OUT="$RUN/traces.jsonl" \
      TRACE_CAP_USD=1 TRACE_PRICE_IN=0 TRACE_PRICE_CACHED=0 TRACE_PRICE_OUT=0 \
      python3 scripts/trace_proxy.py "$PROXY_PORT" >>"$RUN/proxy.log" 2>&1 &
  fi
  PROXY=$!
  sleep 3
}
teacher_down() {
  kill "$PROXY" 2>/dev/null || true
  [ -n "$TEACHER_API" ] || ollama stop slm-teacher >/dev/null 2>&1 || true
  sleep 5
}
if ! done_ collect; then
  teacher_up
  say "collecting (stops starting new tasks after ${COLLECT_HOURS} h; run again to go on)"
  python3 scripts/trace_runner.py collect "$RUN/tasks.json" --proxy "$PROXY_PORT" \
    --model "$STUDENT_OF" --split train --out "$RUN/collect" --seconds $((COLLECT_HOURS * 3600)) || true
  teacher_down
  mark collect
fi
if [ -n "$RETRY" ] && ! done_ retry; then
  teacher_up
  say "the teacher tries once more the tasks it failed"
  python3 scripts/trace_runner.py collect "$RUN/tasks.json" --proxy "$PROXY_PORT" \
    --model "$STUDENT_OF" --split train --out "$RUN/collect" --retry-failed || true
  teacher_down
  mark retry
fi

# ---- 3: the training file --------------------------------------------------
if ! done_ sft; then
  say "training file"
  python3 scripts/slm_make_sft.py "$RUN/traces.jsonl" "$RUN/collect/results.jsonl" "$RUN/sft.jsonl"
  for extra in $EXTRA_SFT; do cat "$extra" >>"$RUN/sft.jsonl"; done
  if [ -n "$SHORT" ]; then
    cargo build --release --bin pixtorium -q
    target/release/pixtorium --assistant-prompt >"$RUN/short.json"
    python3 -c "
import json, sys
sys.path.insert(0, 'scripts')
from slm_make_sft import shortened
c = json.load(open('$RUN/short.json'))
rows = [shortened(json.loads(l), c) for l in open('$RUN/sft.jsonl')]
open('$RUN/sft.jsonl', 'w').write(''.join(json.dumps(r, ensure_ascii=False) + '\\n' for r in rows))
"
  fi
  wc -l "$RUN/sft.jsonl"
  mark sft
fi
# The held-out tasks measure operations never taught: no training row may
# call one (a set once carried 430 such rows into every later model).
python3 scripts/slm_check_sft.py "$RUN/sft.jsonl" || { say "the training file calls held-out operations"; exit 1; }

# ---- 4 and 5: each base: tune, export, judge, time --------------------------
for base in $BASES; do
  name=$(basename "$base")
  if ! done_ "tune-$name"; then
    say "tuning $name ($EPOCHS epochs)"
    "$PY" scripts/slm_tune.py "$SLM/models/$name" "$RUN/sft.jsonl" "$RUN/merged-$name" --epochs "$EPOCHS"
    mark "tune-$name"
  fi
  if ! done_ "export-$name"; then
    say "exporting $name"
    LLAMA_SRC="$SLM/llama.cpp-src" PY="$PY" QUANTIZE="$LLAMA_BIN/llama-quantize" \
      bash scripts/slm_export.sh "$RUN/merged-$name" "$RUN/$name-Q4_K_M.gguf"
    mark "export-$name"
  fi
  if ! done_ "eval-$name"; then
    say "judging $name on the held-out tasks and the benchmark"
    LD_LIBRARY_PATH="$LLAMA_BIN" "$LLAMA_BIN/llama-server" -m "$RUN/$name-Q4_K_M.gguf" --jinja \
      --chat-template-kwargs '{"enable_thinking":false}' \
      --port "$EVAL_PORT" -c 20480 --parallel 1 >"$RUN/server-$name.log" 2>&1 &
    SERVER=$!
    for _ in $(seq 1 120); do curl -sf "http://127.0.0.1:$EVAL_PORT/health" >/dev/null && break; sleep 2; done
    BENCH_SHORT=${SHORT:+1} python3 scripts/trace_runner.py eval "$RUN/tasks.json" --url "http://127.0.0.1:$EVAL_PORT" \
      --model local --split heldout --reps 3 --out "$RUN/eval-$name" || true
    BENCH_SHORT=${SHORT:+1} BENCH_PROVIDER=custom BENCH_URL="http://127.0.0.1:$EVAL_PORT" BENCH_MODEL=local BENCH_REPS=3 \
      python3 scripts/assistant_bench.py >"$RUN/bench-$name.txt" 2>&1 || true
    kill "$SERVER" 2>/dev/null || true
    sleep 3
    {
      echo "== speed, four threads, no card: $name"
      LD_LIBRARY_PATH="$LLAMA_BIN" "$LLAMA_BIN/llama-bench" -m "$RUN/$name-Q4_K_M.gguf" -t 4 -dev none -p 700 -n 64 2>&1 \
        | grep -E 'pp700|tg64' || true
    } >"$RUN/speed-$name.txt"
    mark "eval-$name"
  fi
done

# ---- the summary -----------------------------------------------------------
{
  echo "# Small-model spike $(date +%F)"
  echo
  echo "Teacher: $TEACHER. Tasks: $TRAIN_TASKS train, $HELDOUT_TASKS held out. Epochs: $EPOCHS."
  echo "Training examples kept: $(wc -l <"$RUN/sft.jsonl")"
  for base in $BASES; do
    n=$(basename "$base")
    echo
    echo "## $n"
    echo "Held-out pass rate:"
    tail -3 "$RUN/eval-$n/summary.txt" 2>/dev/null || echo "  (see $RUN/eval-$n/results.jsonl)"
    echo "Benchmark:"; tail -4 "$RUN/bench-$n.txt" 2>/dev/null
    cat "$RUN/speed-$n.txt" 2>/dev/null
  done
} >"$RUN/SUMMARY.md"
say "done: $RUN/SUMMARY.md"
