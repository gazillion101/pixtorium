# /qa-loop

Time-bounded, **tight** QA + bug-fix loop for Pixtorium. Runs continuous
rounds until an absolute deadline, then stops itself cleanly. An explicit
deadline is the only timer, and rounds run back-to-back: the cron is a
durability watchdog, not a pacer. (Adapted from Pixtorium's `/qa-loop`.)

Usage:
- `/qa-loop <duration>`: FRESH start. Duration is `Nh` or `Nm` (e.g. `10h`, `6h`, `90m`).
- `/qa-loop resume`: internal; the watchdog cron fires this to re-enter.
- `/qa-loop stop`: stop now: delete the watchdog, clear state, print a final summary.

---

## 0. Parse `$ARGUMENTS` and establish the deadline

```bash
DEADLINE_FILE=/tmp/pixtorium-qa-loop-deadline
META_FILE=/tmp/pixtorium-qa-loop-meta
STATE_FILE=/tmp/pixtorium-qa-loop-state   # append-only round log: filed/fixed/commits
```

- **`stop`**: go straight to §4 (stop path).
- **A duration `^\d+[hm]$`**: FRESH start (let `DUR=$ARGUMENTS`):
  ```bash
  DUR=10h                                   # = $ARGUMENTS
  num=${DUR%[hm]}; unit=${DUR: -1}
  case "$unit" in h) secs=$((num*3600));; m) secs=$((num*60));; *) echo "bad duration"; exit 1;; esac
  echo $(( $(date +%s) + secs )) > "$DEADLINE_FILE"
  printf '%s QA+fix started=%s deadline=%s\n' "$DUR" "$(date -u +%FT%TZ)" "$(date -u -d "@$(cat "$DEADLINE_FILE")" +%FT%TZ)" > "$META_FILE"
  : > "$STATE_FILE"
  ```
  Then arm the watchdog (§1) and begin the worker (§3).
- **`resume` or empty, and `$DEADLINE_FILE` exists**: RESUME: do **not** reset the deadline or re-arm the cron. Go to §2.
- **No duration and no deadline file**: print usage, stop.

## 1. Arm the watchdog cron (FRESH start only)

```
CronCreate: cron="*/10 * * * *", recurring=true, prompt="/qa-loop resume"
```

A **durability backstop, not a pace**: if a worker turn dies (context full,
API error, crash), re-enter within 10 minutes. Every fire runs the deadline
gate (§2) first. Record the job id in `$STATE_FILE`.

## 2. Deadline gate: FIRST action of EVERY entry (fresh, resume, or cron fire)

```bash
now=$(date +%s); deadline=$(cat /tmp/pixtorium-qa-loop-deadline 2>/dev/null || echo 0)
```

- **`now >= deadline`**: the run is over. Go to §4 (stop path).
- Else: note `remaining=$(( deadline - now ))` and continue to §3. Never
  schedule a wakeup past the deadline.

## 3. Tight worker: rounds BACK-TO-BACK until the deadline or the turn ends

**Do not do one round and yield.** After each round, re-run the §2 gate and
start the next round at once if time remains. **Every message during the
loop contains a tool call**: a message with none ends the turn, and nothing
wakes the loop again (this cost a run 410 minutes). Checkpoint lines ride
along with the next tool call, never alone. After a context compaction the
FIRST action is the §2 gate command, not a recap. Never delete the deadline
file before it passes.

Each round, pick the higher-value of **A (fix)** or **B (QA)**:

**A) FIX an open bug**, preferred whenever a tractable one exists:
1. Pick one: `gh issue list --state open --label bug` (then `usability`).
   Order: blocker, critical, oldest.
2. **Requirements first** (product owner's rule: requirements, then the Agda
   spec if the rule is one the spec covers, then code): add or adjust the
   requirement in `docs/requirements/` before the code. Then the minimal fix,
   no unrelated cleanup, and a test that fails without it (unit test, or an
   e2e test in `tests/e2e_app.rs`).
3. Run **`scripts/gate.sh`** (add `--spec` if selection, history, layers or
   panel rules were touched). Commit only when its exit code is 0.
4. Commit on `main` (single-developer private repo; no PRs). The message
   ends with the trailer lines the session was given:
   `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>` and
   `Claude-Session: <the session URL>`; it says `Fixes #<n>`.
5. **Push in batches**, not per fix (GitHub Actions minutes are limited and
   ran out once): push when 3 fixes are committed, and at the stop. Never
   deploy from the loop (`scripts/deploy.sh` is the owner's call).

**B) QA a surface**, when no tractable open bug remains, or to refresh coverage:
- Exploratory testing from a fresh, untried angle. Web build: `scripts/build-site.sh`,
  serve `build/site`, drive it with Playwright (desktop 1280x800, a short
  window, a 390 px phone, light and dark; **close every browser context you
  open**, leaked contexts exhaust WebGL and make the app look broken). Desktop
  logic: egui_kittest e2e tests; a scratch window only with a scratch
  `PIXTORIUM_SETTINGS` folder and the software renderer.
- **Verify before concluding**: rule out test-setup drift (stale build,
  leaked contexts, GPU out of memory) before filing.
- File real bugs immediately: `gh issue create` with `bug` or `enhancement` +
  `usability`, `web`, `desktop` labels, with exact steps. Append to `$STATE_FILE`.

End every round with a one-line inline checkpoint: `round N · <fix|qa> · <result>`.

## 4. Stop path (deadline passed, or `/qa-loop stop`)

1. `CronDelete` the watchdog (find the id via `CronList` if not in context).
2. Push what is committed (one push), then `rm -f /tmp/pixtorium-qa-loop-deadline /tmp/pixtorium-qa-loop-meta`
   (keep `$STATE_FILE` for the summary, then remove it).
3. Print a final summary: rounds run, issues filed (#s), fixes committed (#s),
   areas covered, anything left open.
4. `PushNotification` a one-line outcome (the user may be away).
5. Stop. Do **not** start another round or re-arm anything.

---

## Constraints (load-bearing)

- **The duration arg is the ONLY timer.** Prose like "away 10h" is never a deadline.
- **Tight, not heartbeat.** Continuous rounds; the cron is a watchdog.
- **Never block on a question mid-loop** (the user is away): make a default
  call, log it in `$STATE_FILE`, keep working.
- **Never idle before the deadline.** No tractable bug means do QA. Stopping
  is gated on the absolute deadline, never on "feels done."
- **Project rules:** American spelling everywhere; never name the product's
  predecessor or its authors in anything shipped; never send the user's
  email to any service; tests must not touch the user's settings (use a
  scratch `PIXTORIUM_SETTINGS`); don't drive the user's own window or load
  their Ollama heavily; kill processes by PID only, never `pkill -f`.
- **Gate by exit code**, never through a pipe to `tail` or `grep`; a failing
  test is never committed.
- **CI minutes are scarce:** Linux CI runs per push; Windows and macOS run
  weekly. Batch pushes (§3 A5).
- **On LLM API error / 429 / 5xx:** brief pause + retry; the watchdog also recovers.
