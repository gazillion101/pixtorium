# A small, fast model for the assistant (design)

Status: proposal, 2026-11-02. Owner's goal: the built-in assistant must be
fast on a computer without a graphics card. This document says why it is
not today, what can be done without training, and how a fine-tuned small
model gets the rest of the way. Nothing here is built yet. Requirement ids
(AS-1xx) are written when the owner approves a phase.

## 0. Product principle (owner, 2026-11-02)

A person runs nothing: they download and select. Everything the assistant
needs is fetched by the app from its own Assistant panel (the model files,
checked against pinned hashes, AS-96), the server that runs the model ships
with the program (AS-93), and the app picks the model that suits the
computer by itself. No command line, no Ollama, no account, no settings
file. Every part of this design is held to that: the prompt state of phase 0
is made in the background by the app, not by the person; the small model is
one download like the others; choosing between the small and the 4B model
is a button, with a default the app chooses from the hardware. Training the
model, generating its data and measuring it are the project's work and never
the user's.

## 1. Summary

- On a CPU the built-in assistant (Qwen3-VL 4B, AS-103) is slow because of
  what it must read before it answers, not because of what it writes. Every
  conversation starts with about **11,300 tokens** of instructions and tool
  definitions (measured below); a CPU reads 40 to 95 tokens a second, so the
  first reply is minutes away, before the model has looked at the picture.
- Phase 0 needs no training: keep the already-read instructions on disk and
  send a compact tool list. It removes most of the wait on the 4B model.
- Phases 1 to 3 fine-tune a 1.7B model (Apache-2.0 base) on verified traces
  of the real editor, so it needs about **700 tokens** of instructions and
  writes tool calls at about 19 tokens a second on the same CPU. The
  estimate for a first request is 10 to 20 seconds on a laptop-class CPU,
  against 2 to 4 minutes today.
- The download falls from 3 GB to about 1.1 GB, and the memory it needs from
  about 6 GB to about 2.5 GB, so the 12 GB warning of AS-81 can go.
- The risk is quality, not speed: whether a 1.7B model, trained on our
  tools, matches the 4B on our benchmark. A three-day spike answers that
  before anything ships (section 8).

## 2. The problem, measured

Measured 2026-11-02 with llama.cpp's `llama-bench`, CPU only (`-dev none`),
4 and 8 threads, on this development machine (a fast desktop CPU; a laptop
is slower, so read these as the good case). Prompt rate is the speed of
reading (prefill); generation rate is the speed of writing.

| Model (Q4) | Size | Reading, 4 threads | Reading, 8 threads | Writing, 4 / 8 threads |
|---|---|---|---|---|
| Gemma 4 E4B (4B class, until AS-103) | 4.3 GiB | 38 to 41 tok/s | 63 to 67 tok/s | 6.4 / 6.0 tok/s |
| Qwen3-4B Instruct 2507 (text, the 4B class of the built-in model) | 2.3 GiB | 44 to 54 tok/s | 77 to 96 tok/s | 9.6 / 9.3 tok/s |
| Qwen3-1.7B | 1.0 GiB | 94 to 129 tok/s | 179 to 202 tok/s | 18.7 / 18.9 tok/s |

What the assistant reads before the person has typed anything
(`src/assistant/mod.rs`, tokenized with the Qwen tokenizer):

| Part | Tokens |
|---|---|
| The system prompt (`SYSTEM`, its recipes, AS-80 to AS-105) | about 3,100 |
| The editor's 25 tool definitions (`model_tools`, 30 KB of JSON schema) | 8,181 |
| **Fixed cost of every conversation** | **about 11,300** |

The server runs with a 16,384-token window (`--ctx-size 16384`), so the
fixed part is 70 % of it; the rest is the conversation, the picture's words
and the results of the tools.

Consequences on a CPU (reading at 44 to 77 tokens/s for the 4B class):

- The first request of a conversation waits **about 150 to 260 seconds**
  before the first token, for the fixed part alone (11,300 tokens at 44 to
  77 tokens/s).
- llama.cpp keeps the key/value cache between requests, so later requests
  in the same session only read what is new. A restart of the server (every
  launch of the app) pays the whole cost again.
- Qwen3-VL also reads the picture through its vision encoder (a few hundred
  tokens and the encoder itself, unmeasured on CPU); the finding models
  already give pictures in words (AS-99, AS-101), so a text-only model
  avoids that cost.
- Writing is the smaller cost: a tool call is 30 to 80 tokens, so 3 to
  8 seconds a call at 9.5 tokens/s, and a request takes one to four calls.

With a graphics card the same prompt is read at 300 to 460 tokens/s (the
same machine, Vulkan), so the wait is under 40 seconds: the problem is the
person without one, which is most laptops.

## 3. Goals and non-goals

Goals

1. First reply of a request in **at most 20 seconds** on a laptop-class CPU
   (4 performance cores, no graphics card), a following request in 10.
2. At least the quality of the current built-in model on the benchmark
   (AS-71, AS-81: floor 38 of 44), and no more tool-calling mistakes (names,
   arguments) than today.
3. A download of 1.5 GB or less and a working set of 3 GB or less.
4. Works offline, no account, nothing leaves the computer (the rest of the
   built-in model's promise).

Non-goals

- Replacing hosted or Ollama models: the person's own model is used as
  today, and the 4B vision model stays available for people who want its
  quality or have a graphics card.
- Generating pictures (the picture model, AS-30), or seeing pictures
  directly: the finding models do the seeing (section 5.4).
- A general chat model: it answers about the editor and edits pictures; an
  off-topic question gets a short, polite refusal.

## 4. Phase 0: no training (worth doing in any case)

Two changes need no new model and cut the wait for the 4B model too.

1. **Keep the read prompt on disk.** llama-server can save and restore the
   key/value state of a slot (`--slot-save-path`, `/slots/0?action=save`
   and `restore`). The first time a model starts, the app reads the fixed
   part once in the background (while the person looks at their picture and
   before they type), saves it keyed by the model file, the prompt's hash
   and the llama.cpp build, and every later start restores it in about a
   second. Cost: the file (about 100 to 400 MB for 11,000 tokens on a 4B
   model; to be measured), a rule for when to drop it (prompt or model
   changed). The very first request after a fresh install still waits, once.
2. **Send a compact tool list.** 25 full schemas are 8,181 tokens; the
   model needs the names, the arguments that matter and one line each. A
   compact form (name, one sentence, argument names with types and allowed
   values; the editor still validates against the full schemas, AS-98) is
   about 1,500 tokens. The operations are already behind one `apply` tool
   with a name argument (`list_operations` lists them), so the schema of
   each operation need not be in the prompt at all.

Expected effect on the 4B model: fixed part from about 11,300 to about 4,600
tokens (the system prompt is trimmed later, phase 2), read once per install
instead of once per launch. The benchmark decides whether the compact list
costs accuracy; it is a prompt change, so it is judged by the benchmark like
every prompt change (AS-71).

Phase 0 alone does not make the 4B model fast on a CPU: it writes at 9 to 10
tokens/s, so a three-call request still takes 20 to 40 seconds. It removes
the minutes, not the seconds.

## 5. Design of the small model

### 5.1 The model

Base: **Qwen3-1.7B** (Apache-2.0, text only, 1.7 B parameters, 28 layers,
1.03 GiB at 4 bits Q4_K_M). Candidates kept for the spike, to be compared
under one recipe:

| Candidate | Why | Concern |
|---|---|---|
| Qwen3-1.7B | multilingual (the app has eight languages), good tool format, Apache-2.0 | the smallest that may hold our recipes |
| Qwen3-4B Instruct 2507, fine-tuned | known to reach 33 of 42 untuned with words for pictures | no speed gain beyond phase 0 |
| Qwen3-0.6B | 3x faster again | probably too small for multi-call plans |
| FunctionGemma 270M | built for tool calls, 58 % to 85 % after tuning on its own benchmark | one-shot calls only, Gemma terms (see 7.4) |

The licence rule of the project applies (training-data line, model-licenses
document): weights and the data they were tuned on must allow commercial
use.

### 5.2 What the model has to do

The assistant's work is narrow: turn a novice's request into one to four
calls of about 150 operations and the selection, history and layer tools,
read the results, and say in one or two sentences what changed. The
benchmark's 22 cases show the shape: "make it warmer", "sharpen it",
"rotate it a quarter turn", "darker hair", "remove the red car", "undo
that", flip, crop, background removal.

### 5.3 A compact protocol

The model is trained on a protocol of ours, not on the JSON schemas:

- **System prompt of 500 to 700 tokens:** who it is, the tone, the few rules
  that cannot be learned from examples (never guess coordinates; check a
  removal; ask when the request has two readings). The recipes of AS-80 to
  AS-105 move into the weights.
- **Tools by index, not by schema:** one line per tool (about 25 lines) and
  the operation names with their parameters in a single compact line each
  (about 1,500 tokens if all 150 are listed; or none, with
  `list_operations` called when needed). The model is trained to need only
  the names.
- **Calls in the usual tool-call format** (the chat template's), so
  llama-server's `--jinja` parser and the app's code stay unchanged.
- **Constrained decoding as a safety net:** the arguments of each call are
  generated under a grammar made from the full schema (llama.cpp's JSON
  schema or GBNF grammar), so a small model cannot write a call the editor
  rejects. The existing validation and plain error messages (AS-98) stay.

### 5.4 Pictures in words

The model is text only, which also drops the 0.5 GB picture part and the
vision encoder's time. The picture arrives as words, as AS-101 already
defines for models that cannot see: Florence-2's description and boxes
(`describe`, `find`), SAM 2.1 for selections by words, PP-OCR for text. The
model learns to use them (`select {shape: words}`, `describe`). A request
that needs real looking ("is this blurry?") is answered from the measured
facts the editor already offers (`image_info`: percentiles, clipping,
mean color).

### 5.5 Operations added after the model was trained

Every release adds operations (Dehaze in 0.6.1). The model must not need
retraining for each one:

- It is trained on tool lists of varying content: operations are added,
  dropped and renamed in the training prompts, with their one-line
  descriptions in the compact list, so reading a description is a skill it
  has. A new operation is listed in the compact list of the shipped prompt
  and the model uses it from its description.
- The weights are refreshed every few releases, or when the benchmark shows
  a drift, and the old model keeps working in between.

### 5.6 Languages

The app has eight languages and people write requests in their own. The
training set includes requests in all eight (written by the teacher and
checked by the translation of the English original), and the benchmark gets
a case in each language per kind of request. Words for the finding models
stay English (the model translates them: AS-99).

### 5.7 Graphics-card tiers and picture generation

The small model also decides what a card with little memory can do. The
assistant figures below are estimates; the picture generator's are measured
(below the table).

| Graphics memory | Assistant | Local picture generation |
|---|---|---|
| 8 GB and more | Qwen3-VL 4B (as now) | yes, one at a time with the assistant unloaded |
| 4 to 6 GB | the small model, or the 4B squeezed (8k window, 8-bit cache, about 4 GB) | yes, with the text encoder on the processor |
| under 4 GB, or integrated graphics | the small model (about 1.8 GB with its cache) | none; the panel says so |

- Generation needs about 6 GB and does not fit beside the assistant (about
  5.7 GB measured). The editor unloads the assistant while a picture is
  generated and loads it again afterwards.
- On a processor alone, generation takes an estimated 1 to 2 minutes at 512
  pixels and 4 to 8 minutes at 1024 pixels; the panel shows an estimate
  before it starts.
- Idea, not verified: the small model and the 4B model share one tool-call
  format, so the same traces and the same prompt state could serve both.
- **Measured 2026-11-02** (FLUX.2 klein 4B at 4 bits through sd-server, 4
  steps, RTX 4090): the weights take 5.3 GB once loaded; a picture adds
  almost nothing at 512 pixels (5.6 GB in all), 0.6 GB more at 768 (5.9 GB)
  and 2.8 GB more at 1024 (8.1 GB, the decoder's working memory). Time on
  the card: 0.6 s at 512, 1.0 s at 768, 1.7 s at 1024. So "about 6 GB" holds
  up to 768 pixels; 1024 pixels needs 8 GB. Still to measure: four threads
  without a card (estimated 1 to 2 minutes at 512), and a 4 to 6 GB card
  with the text encoder on the processor.
- The assistant itself still has to be measured at the tiers' sizes (the
  squeezed 4B, the small model).

## 6. Data

### 6.1 The teacher and the rule about outputs

Training data is generated by a large open model run through the real
editor. **The teacher must be one whose terms allow training another model
on its outputs and shipping that model**: Qwen3's larger models (Apache-2.0)
or DeepSeek (MIT). The terms of hosted frontier models and of Gemma
restrict training other models on their outputs and are not used for this
(to be read again by the owner before generating anything). Record the
teacher, its licence and the date with every data set.

### 6.2 What is generated

For each operation and each tool, requests are written the way a novice
writes them (short, vague, misspelled, in the eight languages), together
with the state they apply to (a picture's facts, a selection or none,
a history of earlier steps, a layer stack). The teacher plays the
assistant against the **real editor in a scratch window** (the same
`scripts/adhoc.py` machinery as the benchmark): every call is really run,
so the traces carry real results and real errors.

### 6.3 Verification (the point of having a deterministic editor)

A trace is kept only if a check passes on the resulting picture or state:
the same kind of check the benchmark uses (`shift(r, 'warm')`,
`called('rotate')`), generalized to one check per kind of request, plus:

- no tool error unless the case is about recovering from one;
- no extra calls (a minimal plan beats a long one);
- the final message is short and says what happened;
- for removals and selections, the thing is found again (AS-102).

Traces that fail are kept as **negatives** for a later preference step,
and the failures of the 4B model on the benchmark are kept as hard
examples.

### 6.4 Size and mix

About 4,000 traces to start: each operation in at least 40 traces, each of
the other tools in 100, 10 % refusals and clarifying questions, 10 %
requests that need no tool ("what does Levels do?"), 15 % multi-step, 15 %
errors to recover from (a selection that is empty, a layer that is locked,
a picture too small), the eight languages in proportion. Public research
reports hundreds of examples already moving a small model from near zero to
about 90 % on function names, and advises 50 to 100 per tool; the numbers
are vendors' and blogs', so the spike measures where ours saturate.

### 6.5 Keeping the benchmark honest

The 22 cases of `scripts/assistant_bench.py` are the shipping gate and are
never in the training data, nor are their paraphrases. A second, held-out
set of about 150 cases (section 8) measures generalization. The generator
excludes any request whose wording is within a small edit distance of a
benchmark case.

A check accepts every operation that does what was asked, not one name
(2026-11-20): the held-out family "emboss" passed only with Emboss, and
the tuned models chose Relief (a gray relief, as if pressed into clay),
which looks the same, so it now takes Emboss, Relief or Color relief, and
Relief and Color relief are held out of training with it (a held-out
family is answered only by operations never trained on).
A request is written for the writer so that its translations keep the
meaning: "make the clothes cooler" came back in five languages as
"more stylish" ("plus stylée", "更酷", "カッコよく", "покруче",
"أكثر أناقة"), so the edit is now asked for as "cooler in color (bluer, a
colder tone)". Scores before this change are rescored the same way when
compared (on 2026-11-19's held-out set: c4 87.7 → 91.4 %, c2 80.7 → 84.8 %,
b4 64.4 → 68.6 %, the ambiguous clothes requests set aside; those models
had been trained on Relief, so their emboss credit is not all
generalization).

## 7. Training and shipping

### 7.1 Training

- LoRA (rank 32 to 64 on all linear layers) on the bf16 weights, or QLoRA
  if memory demands, with Unsloth or TRL, on the RTX 4090 in this
  machine: a 1.7B model trains 4,000 traces of about 1,500 tokens in
  hours, not days. Loss on the assistant turns only.
- Then, if the held-out set shows a gap, one round of rejection sampling
  from the tuned model itself (keep what passes) or DPO on the negatives.
- Merge the adapter, convert to GGUF, quantize to Q4_K_M. Quantization is
  part of the evaluation: the benchmark runs on the quantized file that
  ships, not on the bf16 one.

### 7.2 Serving

The same llama-server as today (AS-93), with `--jinja`, the compact prompt,
the persisted prompt state of phase 0 (now about 700 tokens, so the save
file is small), a 4,096-token window (the 16,384 of today is for the long
fixed part), and the grammar for tool arguments. Threads: the performance
cores.

### 7.3 Choosing the model

The Assistant panel keeps one built-in choice at a time:

- A computer with a usable graphics card (Vulkan or Metal) and 12 GB or
  more keeps Qwen3-VL 4B as the better model, unless the person picks the
  fast one.
- Everything else gets the small model by default (about 1.1 GB), with the
  4B offered as "better answers, slower".

The panel says which is in use and why (AS-83 style), and the benchmark
reports both.

### 7.4 Licences and hosting

- Qwen3: Apache-2.0; the derivative is Apache-2.0 with the notices kept
  (NOTICE, model-licenses document, `assets/licenses/models.json`).
- Training data: our own traces from a permissive teacher (6.1), recorded.
- The weights are hosted on the downloads server like the other models
  (pinned by hash, AS-96). Uploading them is the owner's call.
- Gemma and Llama terms add restrictions on derivatives; they are not used
  as bases.

## 8. Evaluation and go/no-go

Three measures, all on the shipped quantized file:

1. **Quality.** The 22-case benchmark (floor 38 of 44), and a new held-out
   set of about 150 execution-checked cases across the tool surface and the
   eight languages. Each case runs three times; noise is reported.
2. **Tool-call hygiene.** The share of calls the editor rejects, the share
   with an invented operation or argument, the share of runs that end
   without a message.
3. **Speed on a 4-core CPU, no graphics card:** time to the first token of
   a first request, of a following one, and the whole request, for the
   benchmark's cases, on a machine that stands for a laptop (four threads,
   `-dev none`). Reported next to the 4B model.

**Go** when the small model has at least 38 of 44 on the benchmark, is not
worse than the 4B model on the held-out set by more than 5 points, and a
first request takes 20 seconds or less at four threads. **No-go** (stop,
keep phase 0): below 36 of 44 after one round of rejection sampling.

## 9. Plan

| Step | What | Time |
|---|---|---|
| 0 | Phase 0: persisted prompt state, compact tool list; the benchmark decides the list | 1 to 2 days |
| 1 | The 150-case held-out set and the generalized checks | 1 day |
| 2 | Teacher traces through the real editor, verification | 1 day, mostly machine time |
| 3 | The spike: LoRA of Qwen3-1.7B and a second candidate, benchmarks; the real footprint of picture generation (5.7) | 1 day |
| 4 | Go or no-go (section 8) | |
| 5 | Panel: model choice, download, licence rows, requirements AS-106 and on, tests | 2 days |
| 6 | Release with the benchmark and speed numbers in the notes | |

Steps 1 to 4 are the spike (about three days). Step 0 does not depend on
it and is worth doing first.

## 10. Risks and open questions

- **Quality of a 1.7B model.** The main unknown; the spike measures it. If
  it falls short, the same data trains Qwen3-4B Instruct, and with phase 0
  it is faster than today even if not fast.
- **Generalization to phrasings and operations never seen.** Held-out set,
  varied tool lists in training (5.5), the full schema still available to
  the editor's validation.
- **Maintenance.** Each release may need new traces; the generator and
  the checks are part of the repository (the data is not) so a refresh is
  a command, not a project.
- **Teacher terms.** Read and recorded before any generation (6.1).
- **Hosting.** The weights need an upload to the downloads server; owner's
  call.
- **Measurements on other machines.** The numbers above are from one
  development machine at 4 and 8 threads; a thin laptop, an Apple chip
  (faster, Metal) and a low-end desktop should be measured before the
  claims go on the website.
- **Reasoning mode.** Qwen3 can emit long hidden reasoning; the model is
  trained and served with it off, since every token costs time.

## 11. What this needs from the owner

1. Approve phase 0 (it is also the first step of the spike).
2. Approve the three-day spike, using this machine's GPU for training and
   an open teacher (compute only; no paid API).
3. Later: the upload of the weights, and whether the small model becomes
   the default on computers without a graphics card.

## 12. Findings so far (2026-11-02)

- **Baseline.** Qwen3-1.7B, untuned, with the editor's real prompt: 15 of 44
  on the benchmark (the 4B model: 42 of 44). It names operations as if they
  were tools ("warmer", "bright") and does not call `apply`. The tuning has to
  teach the tool format and the operation names, which is what traces are for.
- **Teacher's terms.** DeepSeek's API terms (section 4.2) assign the outputs
  to the user and list "training other models (such as model distillation)"
  among the uses. A third-party summary mentions an anti-distillation clause
  in the licence of the open R1 weights; use the API, not those weights.
  Read the current terms again on the day.
- **The pipeline works end to end** on a toy set: a 14,000-token example
  trains at about 3.4 s per epoch on the RTX 4090 within 20 GB; the merged
  model converts to GGUF and quantizes to Q4_K_M (1.107 GB, as the base).
  Tools: `trace_proxy.py` (records the teacher with a hard spend cap),
  `trace_runner.py` (drives the real editor, collect and eval),
  `slm_make_tasks.py`, `slm_make_sft.py`, `slm_tune.py`, `slm_export.sh`.
- **Plan for the run.** About 400 training tasks (a third of them lost to
  failed checks), 150 held-out tasks including six whole families the
  training never shows, three epochs (about an hour and a quarter), then the
  tuned file on the held-out set and the speed on four threads.

## 13. Candidate bases measured, 2026-11-11 (MiniCPM5-1B and others)

Question from the owner: could MiniCPM5-1B, or a similar model, tuned on our
traces, be the assistant? Measured on this machine, CPU only (`llama-bench
-dev none`, 8 threads, 512 prompt tokens and 64 generated), the shipped
llama.cpp, and on two small tests below. Nothing was tuned.

| Base (file) | Parameters | Size | Reading | Writing | Intent test, 8 languages |
|---|---|---|---|---|---|
| MiniCPM5-1B (Q4_K_M) | 1.08 B (0.68 B without embeddings) | 651 MiB | 258 tok/s at 4 threads, 436 at 8 | 42 to 44 tok/s | **28 of 54** |
| Qwen3.5-0.8B (Q4_K_M) | 0.75 B | 497 MiB | 408 tok/s | 34 tok/s | **45 of 54** |
| Qwen3-1.7B (Q8_0; section 2 has its Q4) | 1.72 B | 1.7 GiB | 178 tok/s | 13.5 tok/s | **47 of 54** |
| Granite 4.0 1B (Q4_K_M) | 1.63 B | 973 MiB | 212 tok/s | 24 tok/s | 43 of 54 |

All four are Apache-2.0 (weights; MiniCPM5's model card, the Qwen3.5 and
Granite repositories say so). The intent test gives the model "a photo editor
user wrote: ..." and six requests (warmer, cooler, brighter, darker,
sharper, blur) in each of English, Spanish, Russian, French, German, Italian,
Arabic, Chinese and Japanese, and asks for one word; temperature 0, no
tools, no tuning, so it measures only whether the words are understood.

**MiniCPM5-1B in detail.** A Llama-architecture dense model, 24 layers, 2
key/value heads (a small cache: good for our long fixed prompt), 131,072
tokens of context, XML-style tool calls with a thinking switch in its chat
template. Its card lists English and Chinese only, and the test agrees: 6 of
6 in English and in Chinese, 4 of 6 in Japanese, then 2 of 6 in Spanish,
Russian, French and Italian, 3 in German and 1 in Arabic. The editor speaks
eight languages, so as the single base it would fail most of them before
tuning starts; our traces would have to teach it the languages as well as
the tools, which is a different and larger job (and the Arabic and Cyrillic
tokenization is also longer, so it loses part of its speed there). On the
editor's own benchmark with the stock prompt it passed 2 of 25 cases (it asks
for an image path, or answers that it cannot, instead of calling `apply`):
that says only that it is untuned, as the 1.7B model's 15 of 44 did. Where it
wins is speed: about 2.3 times the reading and writing of section 2's
Qwen3-1.7B (Q4; against the Q8 file measured today, 2.4 and 3.3 times), so a
700-token compact first request would read in about 2 seconds on 8 threads.

**What this changes in the plan.** Nothing in sections 4 to 9 depends on
the base; the spike's recipe is the same. The candidate table (5.1) changes:

1. **Qwen3.5-0.8B joins the spike as the speed candidate.** It reads about
   as fast as MiniCPM5-1B (408 against 436), writes at 34 tok/s, is smaller
   (497 MiB), and understood eight languages almost as well as the 1.7B
   (45 against 47 of 54). It uses the Qwen tool format the pipeline
   (`slm_tune.py`, the chat template) already handles.
2. **Qwen3-1.7B stays the quality candidate**, as in 5.1.
3. **MiniCPM5-1B is run only if the 8-language need is relaxed or tuned in.**
   If the owner would ship the small model first for English and Chinese
   and keep the 4B for the other languages, it is the fastest option; a
   third arm of the spike (the same tuning data in the eight languages) would
   show whether tuning closes the gap, at the cost of a day of the card.
4. **Granite 4.0 1B** is slower than the Qwen models at no gain here; not run.

**Limits of these numbers.** The intent test is 54 one-word answers, a
screen for understanding and not for tool use; the benchmark above ran each
case once. Speeds are one desktop CPU, so read them against each other, not
as a laptop's. Not checked: MiniCPM5's training data licences (its card names
Ultra-FineWeb and UltraData-SFT-2605; the project's training-data line,
training-data.md, applies before any use), the llama.cpp parser for its tool
format (the stock server answered in prose, not in calls, untuned), and
Qwen3.5-0.8B on the editor's benchmark.

**Next, in order.** (a) Run the editor's 25-case benchmark on Qwen3.5-0.8B
and Qwen3-1.7B untuned for the common baseline; (b) the section 8 spike on
Qwen3.5-0.8B and Qwen3-1.7B with the same traces; (c) decide on MiniCPM5-1B
after reading (b).

## 14. Splitting the picture generator between card and processor (measured 2026-11-11)

FLUX.2 klein 4B at 4 bits, stable-diffusion.cpp's `sd-cli` with its
auto-fit planner (`--max-vram` sets the card's budget; the planner puts each
part where it fits: the picture model, the text encoder, the decoder), 4
steps, euler, 8 threads, RTX 4090 with other programs holding most of its
memory. The parts are 2.3 GiB (picture model), 2.3 GiB (text encoder) and
0.16 GiB (decoder), 4.8 GB in all. Time is one run from a cold start (the
weights are brought from memory each run, so it is slower than a running
server's 0.6 s to 1.7 s); read it against the other rows.

| Budget | Peak card memory | 512 px | 1024 px |
|---|---|---|---|
| none (all on the card) | 3.2 GB | 8.5 s | |
| 4 GiB | 3.2 GB | 8.3 s | 8.8 s (3.9 GB) |
| 3 GiB | 3.2 GB | 8.1 s | |
| 2 GiB | 2.5 GB | 12.9 s | 21.8 s (2.5 GB) |
| 1.5 GiB | 2.1 GB | 21.7 s | |
| 1 GiB | 1.5 GB | 23.8 s | |
| 0.5 GiB | | fails | |
| processor only | 0.4 GB | 172 s | |

So the generator does split: with about 3 GB of card memory it costs nothing
in time, with 2 GB it is about 1.5 times slower, with 1 to 1.5 GB about 3
times, and below 1 GB it does not run. On a processor alone a 512-pixel
picture takes about 3 minutes on this desktop (the estimate in 5.7 was 1 to
2). The text encoder on the processor alone (`--backend te=cpu`) costs about
2 s here; the decoder on the processor costs 16 s more. Peak memory on the
card is lower than 5.7's 5.3 to 8.1 GB because the planner keeps weights in
memory and tiles the decoder. Not measured: a real 8 GB card (other programs
hold this one's memory), a Mac with Metal, an integrated graphics card.

## 15. First tuned run: Qwen3.5-0.8B (2026-11-12 to 13)

`scripts/slm_overnight.sh`, teacher Qwen3.5 27B through Ollama (Apache-2.0),
tasks written by the same teacher: 400 training and 150 held-out requests in
nine languages, 43 families (6 held out whole: oil, glow, posterize, emboss,
motion blur, watercolor). The teacher passed 336 of the 400 in the real
editor; 329 examples were kept after the language filter. LoRA r32, 3 epochs
(27 minutes on the 4090), Q4_K_M 494 MiB.

| | Result | Bar (section 8) |
|---|---|---|
| The 22-case benchmark, 3 runs each | 56 of 66, 37.3 of 44 | go at 38; no-go below 36 |
| The 32-case benchmark | 66 of 96 (the untuned model: near 0) | |
| Held-out, 3 runs each | 208 of 450 (46%) | within 5 points of the 4B (measured next) |
| Held-out, families seen in training | 184 of 285 (65%) | |
| Held-out, families never seen | 24 of 165 (15%) | |
| 4 threads, no card | prompt 290 tok/s, writing 40 tok/s | first request 20 s or less |

It learned the operations it was shown and little else: asked for one it
never saw (posterize, glow), it applies one it knows and says it did what was
asked. Sixty failed runs were stopped by the repeat guard (AS-38's refusals:
six calls of one tool in a row, then three refusals), which works as meant;
the guard is not changed. The first request still carries the full 11k-token
prompt (about 39 s on 4 threads); the 20 s bar needs the compact prompt of 5.3.

Second round (decided by the owner, 2026-11-13: "keep fine tuning, we're
close enough"): a training family for every catalog operation a request on
one open picture can use (outside the six held-out operations), four
languages each in turn; the teacher tries once more every task it failed
(rejection sampling); the held-out set stays the same. The 4B is run on that
held-out set for the comparison; Qwen3-1.7B is tuned only on the round-two
data (owner: wait for the whole command corpus).

## 16. A constructed corpus: requests written backwards from the calls (owner, 2026-11-13)

The owner: the corpus has to be exhaustive, and since the examples are
constructed, the calls are known before the request is: write, for each
tool or sequence of tools, the requests a person might type that call for
it. A teacher deciding what to call is needed only where the answer is a
judgment.

1. **Requests from calls.** For every catalog operation (its title,
   description and parameter schema from `list_operations`), a writer model
   produces requests in the nine languages, with the parameters each one
   implies ("a touch of vignette": amount -15; "dark corners": -50).
   Parameters are checked against the schema (names, types, ranges) before
   they are used. `scripts/slm_scripted.py plan`.
2. **The calls are played, not chosen.** A scripted model server answers
   the editor with the planned calls one by one, so the editor's own loop
   produces the conversation (its tool results, its checks), exactly as the
   student will see it. Only the closing reply is written by a model, from
   that transcript, in the request's language. The trace proxy records it as
   it records a teacher; the run's check (the operation was used and the
   picture changed) keeps only the plays that worked.
   `scripts/slm_scripted.py serve`.
3. **Sequences** come from verified teacher traces (select then apply, find
   then remove) and are written backwards the same way.
4. **What else the corpus needs:** requests no tool should answer
   (questions about the editor, what it can do), requests it cannot do
   (said plainly), follow-ups (more, less, undo that), and the amounts and
   tones of the nine languages.
5. **Several runners at once:** each has its own scratch-window state
   (`ADHOC_STATE`), proxy and scripted server, and a shard of the tasks.

The six held-out operations stay out of training while the held-out set
measures what the model does with an operation it never saw; the model that
ships is then trained on all of them.
