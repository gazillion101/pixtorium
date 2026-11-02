#!/usr/bin/env python3
"""LoRA tuning of a small chat model on recorded traces
(docs/design/assistant-small-model.md, section 7). Needs torch, transformers
and peft (not part of the app's build).

The loss is taken on the assistant turns of each example only (the system
prompt, the tools, the user's words and the tool results are context), and
only the positions of those turns go through the output layer, so a 13,000
token conversation fits in a 24 GB card.

  python3 scripts/slm_tune.py MODEL_DIR sft.jsonl OUT_DIR [--epochs 3] [--lr 1e-4] [--rank 32]

OUT_DIR gets the merged model in bf16, ready for llama.cpp's converter.
"""
import argparse
import json
import random
import re

import torch
from peft import LoraConfig, get_peft_model
from transformers import AutoModelForCausalLM, AutoTokenizer

ASSISTANT = re.compile(r'<\|im_start\|>assistant\n(.*?<\|im_end\|>)', re.S)


def encode(tok, row, limit):
    """Token ids and the mask of the positions the loss is taken on."""
    text = tok.apply_chat_template(row['messages'], tools=[{'type': 'function', 'function': t} for t in row['tools']],
                                   tokenize=False, enable_thinking=False)
    enc = tok(text, return_offsets_mapping=True, add_special_tokens=False)
    spans = [m.span(1) for m in ASSISTANT.finditer(text)]
    mask = [any(a <= s < b for a, b in spans) for s, _ in enc['offset_mapping']]
    ids = enc['input_ids']
    return (ids[:limit], mask[:limit]) if len(ids) > limit else (ids, mask)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('model')
    ap.add_argument('data')
    ap.add_argument('out')
    ap.add_argument('--epochs', type=int, default=3)
    ap.add_argument('--lr', type=float, default=1e-4)
    ap.add_argument('--rank', type=int, default=32)
    ap.add_argument('--limit', type=int, default=16384)
    ap.add_argument('--accum', type=int, default=8)
    a = ap.parse_args()

    tok = AutoTokenizer.from_pretrained(a.model)
    model = AutoModelForCausalLM.from_pretrained(a.model, torch_dtype=torch.bfloat16).cuda()
    model.gradient_checkpointing_enable(gradient_checkpointing_kwargs={'use_reentrant': False})
    model.train()  # checkpointing only works in training mode (there is no dropout)
    model.enable_input_require_grads()
    model = get_peft_model(model, LoraConfig(
        r=a.rank, lora_alpha=2 * a.rank, lora_dropout=0.0, task_type='CAUSAL_LM',
        target_modules=['q_proj', 'k_proj', 'v_proj', 'o_proj', 'gate_proj', 'up_proj', 'down_proj']))
    rows = [encode(tok, json.loads(line), a.limit) for line in open(a.data)]
    rows = [(i, m) for i, m in rows if any(m)]
    print(f'{len(rows)} examples, longest {max(len(i) for i, _ in rows)} tokens', flush=True)
    params = [p for p in model.parameters() if p.requires_grad]
    opt = torch.optim.AdamW(params, lr=a.lr, weight_decay=0.0)
    steps = a.epochs * len(rows) // a.accum
    sched = torch.optim.lr_scheduler.LambdaLR(opt, lambda s: min(1.0, (s + 1) / 5) * max(0.05, 1 - s / max(1, steps)))
    inner = model.base_model.model  # the causal model under the adapters
    random.seed(0)
    step = 0
    for epoch in range(a.epochs):
        random.shuffle(rows)
        total, count = 0.0, 0
        for n, (ids, mask) in enumerate(rows):
            x = torch.tensor([ids], device='cuda')
            hidden = inner.model(input_ids=x).last_hidden_state[0]
            # position t predicts token t + 1
            pos = [t for t in range(len(ids) - 1) if mask[t + 1]]
            logits = inner.lm_head(hidden[pos]).float()
            target = torch.tensor([ids[t + 1] for t in pos], device='cuda')
            loss = torch.nn.functional.cross_entropy(logits, target)
            (loss / a.accum).backward()
            total, count = total + loss.item(), count + 1
            if (n + 1) % a.accum == 0:
                torch.nn.utils.clip_grad_norm_(params, 1.0)
                opt.step()
                sched.step()
                opt.zero_grad()
                step += 1
        print(f'epoch {epoch + 1}: loss {total / count:.4f} ({step} steps)', flush=True)
    model = model.merge_and_unload()
    model.save_pretrained(a.out, safe_serialization=True)
    tok.save_pretrained(a.out)
    print('saved', a.out)


if __name__ == '__main__':
    main()
