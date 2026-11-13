#!/usr/bin/env bash
# Plays a constructed task file (scripts/slm_scripted.py plan) into the real
# editor with N runners side by side, and makes the training file
# (docs/design/assistant-small-model.md, section 16).
#
#   scripts/slm_scripted_collect.sh TASKS OUT [N]
#
# Each runner has its own nested X display (Xephyr, so the scratch windows stay
# off the owner's screen, UX-415), scripted server, recording proxy and share
# of the tasks; a task that fails is tried once more (most failures are the
# harness's: a sample photo slow to open). The closing replies are written by
# DeepSeek (DEEPSEEK_API_KEY, or .env), at most SCRIPTED_CAP_USD per runner.
# Running the same command again goes on where it stopped.
set -uo pipefail
cd "$(dirname "$0")/.."
TASKS=$1
OUT=$2
N=${3:-4}
CAP=${SCRIPTED_CAP_USD:-1}
mkdir -p "$OUT"
if [ -z "${DEEPSEEK_API_KEY:-}" ] && [ -f .env ]; then
  DEEPSEEK_API_KEY=$(sed -n 's/^DEEPSEEK_API_KEY=//p' .env | tr -d "\"' ")
fi
export DEEPSEEK_API_KEY
say() { echo "[$(date +%H:%M:%S)] $*"; }

cargo build --release --bin pixtorium -q || exit 1
pids=()
cleanup() { kill "${pids[@]}" 2>/dev/null; }
trap cleanup EXIT

shard() {
  local i=$1 d=$((120 + i)) sp=$((8300 + 2 * i)) pp=$((8301 + 2 * i)) dir="$OUT/shard-$i"
  mkdir -p "$dir"
  Xephyr ":$d" -screen 1280x800 -br -ac -noreset -title "Pixtorium test windows $i" >"$dir/xephyr.log" 2>&1 &
  local x=$!
  SCRIPTED_CAP_USD=$CAP python3 scripts/slm_scripted.py serve "$sp" >"$dir/scripted.log" 2>&1 &
  local s=$!
  TRACE_UPSTREAM="http://127.0.0.1:$sp/v1" TRACE_KEY=none TRACE_OUT="$dir/traces.jsonl" TRACE_CAP_USD=1 \
    TRACE_PRICE_IN=0 TRACE_PRICE_CACHED=0 TRACE_PRICE_OUT=0 \
    python3 scripts/trace_proxy.py "$pp" >"$dir/proxy.log" 2>&1 &
  local p=$!
  sleep 3
  for retry in "" --retry-failed; do
    ADHOC_DISPLAY=":$d" python3 scripts/trace_runner.py collect "$TASKS" --proxy "$pp" \
      --plan-url "http://127.0.0.1:$sp" --model scripted --split train --shard "$i/$N" \
      --out "$dir/collect" $retry >>"$dir/run.log" 2>&1
  done
  curl -s "http://127.0.0.1:$sp/_spent" >"$dir/spent.json"
  kill "$s" "$p" "$x" 2>/dev/null
  python3 scripts/slm_make_sft.py "$dir/traces.jsonl" "$dir/collect/results.jsonl" "$dir/sft.jsonl" >>"$dir/run.log" 2>&1
}

say "playing $(python3 -c "import json,sys;print(len(json.load(open(sys.argv[1]))))" "$TASKS") tasks with $N runners into $OUT"
for i in $(seq 0 $((N - 1))); do
  shard "$i" &
  pids+=($!)
done
wait
cat "$OUT"/shard-*/sft.jsonl >"$OUT/sft.jsonl"
say "done: $(wc -l <"$OUT/sft.jsonl") examples; $(cat "$OUT"/shard-*/collect/results.jsonl | python3 -c "
import json,sys
r=[json.loads(l) for l in sys.stdin]
last={}
for x in r: last[x['id']]=last.get(x['id'],False) or x['passed']
print(f'{sum(last.values())} of {len(last)} tasks passed')")"
