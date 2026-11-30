"""Allenamento LoRA a memoria ridotta per l'AI integrata (fork), con MLX sul Mac.

Con `mlx_lm lora` gli strati GatedDeltaNet di Qwen 3.5 chiedono circa 6 GB ogni 1.000 token
per il calcolo all'indietro: con i nostri prompt (1.500-1.800 token) si supera il limite della
GPU di un Mac da 16 GB. Qui il prompt passa nel modello **senza gradienti** (stato e cache
vengono dal passaggio in avanti) e la perdita si calcola solo sulla risposta (circa 300 token).
I pesi LoRA cambiano anche la lettura del prompt, ma il gradiente arriva solo dalla risposta:
un'approssimazione comune. Anche la risposta si calcola a pezzi (`--chunk`, vedi
`example_loss_and_grad`): così il picco resta intorno a 6 GB.

Gli adattatori si salvano nel formato di mlx-lm, quindi `mlx_lm fuse` li unisce al modello.

  tools/venv/bin/python scripts/ai-locale/train_lora.py --model models/hf/Qwen3.5-0.8B \\
      --data data/train --out runs/NAME/adapters --epochs 2
"""

import argparse
import json
import math
import random
import time
from pathlib import Path

import mlx.core as mx
import mlx.nn as nn
import mlx.optimizers as optim
from mlx.utils import tree_flatten, tree_map
from mlx_lm import load
from mlx_lm.models.cache import make_prompt_cache
from mlx_lm.tuner.utils import linear_to_lora_layers


def encode(tok, messages):
    """Token del prompt (con l'inizio della risposta dell'assistente, come in llama-server) e
    della risposta con il segno di fine."""
    prompt = tok.apply_chat_template(messages[:-1], tokenize=False, add_generation_prompt=True)
    answer = messages[-1]["content"] + "<|im_end|>"
    return (tok.encode(prompt, add_special_tokens=False),
            tok.encode(answer, add_special_tokens=False))


def load_set(tok, path):
    with open(path, encoding="utf-8") as f:
        return [encode(tok, json.loads(line)["messages"]) for line in f if line.strip()]


def prefill(model, prompt):
    """Stato del modello dopo il prompt, senza gradienti; l'ultimo token del prompt resta
    fuori perché la sua previsione (il primo token della risposta) entra nella perdita."""
    cache = make_prompt_cache(model)
    model.eval()
    model(mx.array(prompt[:-1])[None], cache=cache)
    mx.eval([c.state for c in cache])
    model.train()
    return cache


def loss_fn(model, cache, inputs, targets):
    logits = model(inputs[None], cache=cache)[0].astype(mx.float32)
    return nn.losses.cross_entropy(logits, targets).mean()


def chunks(n, size):
    """Pezzi di lunghezza simile, nessuno sotto i 16 token (il kernel dell'attenzione per
    poche query non ha il calcolo all'indietro)."""
    count = max(1, min(math.ceil(n / size), n // 16))
    step = math.ceil(n / count)
    return [(s, min(n, s + step)) for s in range(0, n, step)]


def example_loss_and_grad(model, value_and_grad, example, chunk):
    """Perdita e gradienti della risposta, a pezzi di circa `chunk` token: la memoria del
    calcolo all'indietro dei GatedDeltaNet cresce di circa 43 MB per token (19 GB per una
    risposta di 400 token). Tra un pezzo e l'altro lo stato del modello passa come costante
    (truncated backpropagation through time)."""
    prompt, answer = example
    cache = prefill(model, prompt)
    inputs = [prompt[-1]] + answer[:-1]
    n = len(answer)
    total, acc = 0.0, None
    for s, e in chunks(n, chunk):
        loss, grads = value_and_grad(model, cache, mx.array(inputs[s:e]), mx.array(answer[s:e]))
        w = (e - s) / n
        grads = tree_map(lambda g: g * w, grads)
        acc = grads if acc is None else tree_map(mx.add, acc, grads)
        mx.eval(loss, acc, [c.state for c in cache])
        total += loss.item() * w
    return total, acc


def validate(model, data):
    total = 0.0
    model.eval()
    for prompt, answer in data:
        cache = make_prompt_cache(model)
        model(mx.array(prompt[:-1])[None], cache=cache)
        logits = model(mx.array([prompt[-1]] + answer[:-1])[None], cache=cache)[0]
        loss = nn.losses.cross_entropy(logits.astype(mx.float32), mx.array(answer)).mean()
        total += loss.item()
    model.train()
    return total / max(1, len(data))


def save(model, out, config):
    out.mkdir(parents=True, exist_ok=True)
    mx.save_safetensors(str(out / "adapters.safetensors"),
                        dict(tree_flatten(model.trainable_parameters())))
    with open(out / "adapter_config.json", "w") as f:
        json.dump(config, f, indent=2)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", required=True)
    ap.add_argument("--data", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--epochs", type=float, default=2.0)
    ap.add_argument("--accum", type=int, default=8)
    ap.add_argument("--lr", type=float, default=1e-4)
    ap.add_argument("--rank", type=int, default=16)
    ap.add_argument("--scale", type=float, default=20.0)
    ap.add_argument("--dropout", type=float, default=0.05)
    ap.add_argument("--layers", type=int, default=-1)
    ap.add_argument("--eval-every", type=int, default=50, help="aggiornamenti tra le validazioni")
    ap.add_argument("--valid-n", type=int, default=40)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--chunk", type=int, default=96,
                    help="token della risposta per ogni calcolo dei gradienti")
    args = ap.parse_args()

    random.seed(args.seed)
    mx.random.seed(args.seed)
    model, tok = load(args.model)
    model.freeze()
    layers = len(model.layers) if args.layers < 0 else args.layers
    lora = {"rank": args.rank, "scale": args.scale, "dropout": args.dropout}
    linear_to_lora_layers(model, layers, lora)
    trainable = sum(v.size for _, v in tree_flatten(model.trainable_parameters()))
    total = sum(v.size for _, v in tree_flatten(model.parameters()))
    print(f"parametri allenabili: {trainable / 1e6:.1f} M su {total / 1e6:.0f} M", flush=True)

    train = load_set(tok, Path(args.data) / "train.jsonl")
    valid = load_set(tok, Path(args.data) / "valid.jsonl")[: args.valid_n]
    updates = math.ceil(len(train) * args.epochs / args.accum)
    warmup = min(50, updates // 10)
    schedule = optim.join_schedules(
        [optim.linear_schedule(1e-6, args.lr, warmup),
         optim.cosine_decay(args.lr, max(1, updates - warmup), args.lr / 10)],
        [warmup],
    )
    opt = optim.AdamW(learning_rate=schedule, weight_decay=0.01)
    value_and_grad = nn.value_and_grad(model, loss_fn)
    config = {"fine_tune_type": "lora", "num_layers": layers, "lora_parameters": lora,
              "model": args.model}
    out = Path(args.out)
    print(f"esempi {len(train)}, aggiornamenti {updates}, validazione {len(valid)}", flush=True)
    print(f"validazione iniziale: {validate(model, valid):.3f}", flush=True)

    model.train()
    order = []
    best = float("inf")
    start = time.time()
    for step in range(1, updates + 1):
        acc = None
        losses = []
        for _ in range(args.accum):
            if not order:
                order = list(range(len(train)))
                random.shuffle(order)
            loss, grads = example_loss_and_grad(model, value_and_grad, train[order.pop()],
                                                args.chunk)
            acc = grads if acc is None else tree_map(mx.add, acc, grads)
            mx.eval(acc)
            losses.append(loss)
        opt.update(model, tree_map(lambda g: g / args.accum, acc))
        mx.eval(model.trainable_parameters(), opt.state)
        if step % 10 == 0:
            el = time.time() - start
            print(f"passo {step}/{updates} perdita {sum(losses) / len(losses):.3f} "
                  f"memoria {mx.get_peak_memory() / 1e9:.1f} GB "
                  f"{el / step:.1f} s/passo, mancano {el / step * (updates - step) / 60:.0f} min",
                  flush=True)
        if step % args.eval_every == 0 or step == updates:
            v = validate(model, valid)
            print(f"passo {step}: validazione {v:.3f}", flush=True)
            if v < best:
                best = v
                save(model, out, config)
                print(f"  salvato (migliore finora)", flush=True)
    print(f"fatto in {(time.time() - start) / 60:.0f} min, validazione migliore {best:.3f}")


if __name__ == "__main__":
    main()
