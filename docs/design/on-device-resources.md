# On-device models: onboarding and graphics memory (plan)

Status: plan, 2026-11-11. Owner's goal: the packaged assistant and picture
generator work on an 8 GB gaming card, a smaller Mac (a MacBook Air) and a
computer with no card at all (project memory: hardware targets). A person
downloads, selects, and it works; they never meet a memory error.
Requirement ids are written when each phase is approved.

## 1. What is true today (read from the code)

- **The assistant** is llama-server with Qwen3-VL 4B (Q4_K_M, picture part
  Q8_0, about 3 GB). It already fits its layers to the free card memory
  (`--fit-target`, a 1536 MiB margin) with a 16k context and one slot
  (`src/assistant/local.rs`). Nothing else in the app knows how much card
  memory is left, or tells the server to leave room.
- **Onboarding** (`src/ui/onboarding.rs`) offers a provider choice and the
  finding models' download. Its only look at the hardware is a warning below
  12 GB of *system* memory (AS-81), which is the wrong test for an 8 GB card
  (the 4B fits one comfortably) and no help for a Mac.
- **Picture generation** is a hosted service or "a server on this computer"
  the person starts themselves (`src/assistant/picture.rs`, AS-36). It is not
  shipped. FLUX.2 klein 4B on device is issue #553.
- **The finding, matting and upscaling models** run through ONNX Runtime on
  the processor unless the person ticks the graphics card (`ai_gpu`); a GPU
  provider that fails falls back to the processor (OM-19, #305).
- **The editor's own canvas** uses the card too (wgpu textures), and the
  memory check of W-35 looks at system memory only.
- So there are three runtimes (llama-server, ONNX, and later the picture
  server), each deciding alone what to take.

Measured (this plan's basis; `assistant-small-model.md` sections 13 and 14):
the picture model fits 3 to 4 GB of card memory at no cost in time, 2 GB at
1.5 times, 1 to 1.5 GB at 3 times, a processor alone about 3 minutes at 512
pixels. The 4B assistant weights are about 3 GB. Not yet measured:
assistant and generator together at an 8 GB budget, a real 8 GB card, a Mac.

## 2. The machine, in tiers

One function reads the computer and names what it can run. Memory is the
card's for a discrete card, and the shared memory for Apple silicon (where
the system, the editor and the models all draw on it).

| Tier | Example | Assistant | Pictures on this computer | Models on the card |
|---|---|---|---|---|
| A: card 12 GB and more | 4070 Ti, 3090 | the 4B, resident | resident with it | all |
| B: card 6 to 11 GB | 3060, 4060, 8 GB gaming cards | the 4B | one at a time with the assistant, or both at a 3 GB budget for pictures | only while idle |
| C: card 3 to 5 GB, or an Apple chip with 8 GB | MacBook Air 8 GB | the small tuned model if it passes its spike, else the 4B on the processor with a compact prompt | at 2 to 3 GB, assistant unloaded meanwhile | none while the generator runs |
| D: no usable card, or a Mac with 16 GB or more and no wish for more | thin laptop | small model on the processor | slow (about 3 minutes), said before it starts | none |

An Apple chip with 16 GB or more is tier B in practice. The boundaries are
set from the measurements of phase D, not from this table.

## 3. Work, in order

### Phase A: know the machine (2 days)

- A1 A `Hardware` profile: system memory total and free (exists in `mem.rs`),
  cores, and for each compute device its kind (CUDA, Vulkan, Metal), name,
  total and free memory. Source: llama-server's own device listing, which
  ships with the app and sees CUDA, Vulkan and Metal alike; NVIDIA's
  management library where present as a cross-check. Apple silicon: shared
  memory with the working-set limit the system reports.
- A2 `tier(profile)` with the table above; a test per boundary with synthetic
  profiles. `PIXTORIUM_HARDWARE` overrides the profile (like
  `PIXTORIUM_FREE_MEMORY_MB`) so every tier is testable on any machine.
- A3 Requirement ids and the footprint table: a measured size for each
  component (assistant at its context, each ONNX model, the generator at 512
  and 1024 pixels, the canvas for a picture of N megapixels), kept in one
  file and checked by a test against the real files.

### Phase B: onboard correctly (3 days)

- B1 A step in the welcome, "Your computer": in plain words, what was found
  ("an NVIDIA card with 8 GB") and what that means ("the assistant and
  picture making both run here"), with one button, **Set up for this
  computer**, listing the downloads with their sizes (assistant about 3 GB,
  finding models about 1 GB, picture model about 5 GB), the free disk space,
  and "everything works offline afterwards". Optional parts are tick boxes;
  nothing downloads without the click. Skippable; reachable later from
  Settings and from the Assistant tab.
- B2 Downloads queued, one progress line, resumable, hash-checked (AS-96),
  and the disk check before the first byte. The panel says what is left.
- B3 AS-81's 12 GB warning is replaced by the tier's wording ("this computer
  will be slow at pictures: about 3 minutes each; a hosted model is faster").
  The hosted and Ollama choices stay one click away.
- B4 Settings, "Models on this computer": each model, its size, where it
  runs (card or processor), remove and download; the tier and a button to
  set up again after a hardware change (a new card, a new Mac).
- B5 Tests: end-to-end by label for each tier (hardware override), the eight
  languages, the web build says it has no local models and offers hosted
  ones.

### Phase C: manage graphics memory (5 to 6 days)

- C1 **One resource manager** that owns the budget: the free card memory
  minus a margin for the canvas and the system. Components register their
  footprints (A3); a request to load asks the manager, which grants, or
  unloads the least recently used idle component to make room, or says to run
  on the processor. One place, one rule; the assistant, the ONNX models and
  the generator never decide alone.
- C2 **The assistant server** gets its budget from the manager: layer
  placement, context size, and an 8-bit cache for a small budget. It can be
  stopped to give room to the generator and restarted afterwards; the cost of
  a restart is measured in phase D, and the compact prompt of
  `assistant-small-model.md` phase 0 keeps it short.
- C3 **The generator** ships (stable-diffusion.cpp, MIT, with the picture
  model and its text encoder as downloads) and starts on demand with the
  manager's budget as its limit (`--max-vram`: it places the picture model,
  the text encoder and the decoder by what fits, measured in section 14 of
  the small-model design); it stops after a quiet minute. Replaces the
  hand-started server of AS-36 as the default; that stays as a choice.
- C4 **The ONNX models** use the card only when the manager has room and
  unload when idle; otherwise they run on the processor (OM-19's fallback,
  made automatic).
- C5 **Out of memory is never an error the person sees.** Each component
  retries with a smaller budget or on the processor, and the interface says
  in words what happened ("making room for the picture model", "this one ran
  on the processor because the card is busy").
- C6 The Assistant and Settings panels show the use: "Models: 4.1 of 8 GB on
  the card; picture model unloaded".
- C7 Tests: the manager against a fake device (grants, eviction order,
  concurrent requests, a component that fails to load); end-to-end with the
  hardware override; a ballast test on the development machine that holds
  most of its card, so an 8 GB card is simulated and the whole path (assistant
  then picture then assistant) is run for real.

### Phase D: measure on the targets (2 days, and the owner's Mac)

Assistant and generator together at an 8 GB budget; the restart cost of the
assistant; a Mac with Metal (builds of llama.cpp and stable-diffusion.cpp,
signed and notarized with the app's other binaries); a card from AMD or Intel
over Vulkan; a Windows machine. The tier boundaries are then fixed.

### Phase E: the small model (the spike, 3 days, GPU shared with D)

Qwen3.5-0.8B and Qwen3-1.7B tuned on traces (design document, sections 8 to
13). Its result decides what tier C runs. Independent of A to C, so it runs
beside them, but it and phase D both use the development card, so they are
scheduled, not parallel.

## 4. Order and size

A, then B and C1 to C2 in parallel, then C3 to C7, then D; E beside them.
About 16 to 18 working days with D's owner-side Mac checks. A and B alone
(about 5 days) already fix what a new person sees, with the assistant as it
is; C is what makes the picture model safe to ship.

## 5. Decisions (owner, 2026-11-11)

1. **The generator is bundled** (stable-diffusion.cpp, MIT); its models are
   downloaded on request.
2. **Disk**: the full set is about 9 GB (assistant 3, finding models 1,
   picture model 5), offered as ticked boxes with sizes, never downloaded
   without a click, and **explained**: the setup step says what each part is
   for, what the person loses without it, that it works offline afterwards,
   and where it is kept and how to remove it.
3. **Cards**: NVIDIA (CUDA), Apple (Metal) and anything Vulkan (AMD, Intel),
   from the start.
4. **A MacBook Air is available** to measure on (phase D); the extra Mac
   binaries are signed and notarized with the app's others.
5. **Tier C default** (an 8 GB Mac or a 3 to 5 GB card): the 4B model with
   the assistant unloaded while a picture is made; the small tuned model
   takes over where its spike passes.
6. **Licence check** of the generator's models for shipping (klein 4B and its
   text encoder), recorded in the model-licenses document before C3: still
   to do.

## 6. Status (2026-11-11, for 0.8)

| Phase | State |
|---|---|
| A: the hardware profile and tiers (OM-25) | done |
| B: the welcome's Your computer step, the parts and the disk (OM-26); Settings, Models on this computer (OM-30) | done |
| C1: the manager (OM-27) | done |
| C2: the assistant's server asks it | done |
| C3: the picture generator ships and starts on demand (OM-29, OM-28) | done for Linux (built here), Windows (the project's release, pinned) and macOS (built by CI with Metal, **not yet run on a Mac**) |
| C4: on-device models go on the card only with room | done |
| C5, C6: the notes in words, the usage readout | done |
| C7: the ballast test | `examples/hold_vram.rs` and `examples/try_manager.rs`, run by hand; see section 7 |
| D: the targets | the card at an 8 GB budget by ballast: section 7; the MacBook Air, an AMD or Intel card and Windows: still to run |
| E: the small tuned model | not started (the spike needs the owner's go) |

Known limits: the Linux picture server needs glibc 2.39 (Ubuntu 24.04, Fedora
40, Debian 13), and where it cannot start the app says picture making is not
available; Windows on Arm and Intel Macs have no picture server; the
processor-only picture takes about four minutes at 512 pixels.

## 7. The two models on one card, run for real (2026-11-11)

`examples/hold_vram.rs` holds 15 GiB of the development card, leaving about
6.5 GB free, as on an 8 GB card with the desktop on it; `examples/try_manager.rs`
then asks, through the program's own code, for the assistant, a picture, and
the assistant again (the earlier Gemma 4 E4B model stood in for the assistant,
5.8 GB):

| Step | Card free after | The manager holds | Note shown |
|---|---|---|---|
| start | 6.5 GB | nothing | |
| the assistant is asked | 2.4 GB | assistant, squeezed to 5.0 GB | the card is nearly full, the assistant uses less and runs more slowly |
| a 512-pixel picture is asked (4.5 s) | 6.4 GB | picture model, 3.3 GB | the assistant was unloaded while the picture is made, and loads again when asked |
| the assistant is asked again | 2.4 GB | assistant, 5.8 GB | the picture model was unloaded for the assistant |

The first run found a deadlock (the assistant asked the manager for room
while holding its lock and called the function that takes the same lock); it
is fixed and tested (`the_assistant_makes_room_without_waiting_on_its_own_lock`).
The processor-only path also ran: a picture in 233 s with no card, and found
a bug that only a slow picture shows (the quiet-minute timer stopped the
server under a picture in the making; fixed, `a_picture_in_the_making_is_busy`).

## 8. Trying it on a Mac (an unsigned build)

On the MacBook Air (Apple silicon, macOS 13 or later), with the Xcode command
line tools, Rust and `brew install cmake`:

```
git pull
bash scripts/build_sd.sh macos-arm64      # the picture server with Metal: 10 to 20 minutes
python3 scripts/package.py macos arm64    # a .dmg in dist/, unsigned: right-click > Open the first time
```

(`package.py` also fetches the assistant's server, llama.cpp's own Metal
build.) Or from GitHub: Actions > release > Run workflow > macos (10 times the
minutes of Linux). Then, in the app:

1. **The welcome** (Help › Welcome and setup…): *Your computer* should name the
   chip and its memory (an 8 GB Air reports about 5.4 GB to use: tier C, 16 GB
   about 11 GB: tier B) and say what that means; the parts and their sizes
   should look right.
2. **Download** the picture model and the assistant (the parts ticked), then
   in the Assistant tab choose Picture model: *Built in (FLUX.2 klein)* and ask
   for a picture; note the time at 512 pixels, and whether the assistant and
   the picture model take turns (Settings, the gear: *Models on this computer*
   shows what is loaded and the memory in use) with the notes in words.
3. **Report**: the chip, the memory, the tier shown, the time of the first
   picture (cold) and the second, whether the assistant answered after a
   picture, and any message that read wrongly. The `sd-server.log` in
   `~/Library/Application Support/Pixtorium/` says what the picture server did.

If `build_sd.sh` fails, the first lines of its output say which step; the
script is the only part of this nobody has run on a Mac yet.
