"""Unisce gli adattatori LoRA ai pesi originali di Hugging Face (fork, AI integrata).

`mlx_lm fuse` salva i pesi nella disposizione interna di MLX (per Qwen 3.5: normalizzazioni
con +1 e convoluzioni ruotate) e lo script di conversione di llama.cpp, che si aspetta quella
originale, li rovina. LoRA cambia solo gli strati lineari, che hanno la stessa forma nei due
formati: qui si aggiunge a ciascuno la sua correzione, W + scale · (A·B)ᵀ, e tutto il resto
resta com'era nei file originali.

  tools/venv/bin/python scripts/ai-locale/merge_lora.py --base models/hf/Qwen3.5-0.8B \\
      --adapters runs/NAME/adapters --out runs/NAME/merged
"""

import argparse
import json
import shutil
from pathlib import Path

import mlx.core as mx


def hf_key(mlx_name):
    """Nome del peso originale per un modulo di MLX (prefissi di Qwen 3.5 e dei modelli
    solo testo)."""
    if mlx_name.startswith("language_model.model."):
        return "model.language_model." + mlx_name[len("language_model.model."):] + ".weight"
    if mlx_name.startswith("language_model."):
        return mlx_name[len("language_model."):] + ".weight"
    return mlx_name + ".weight"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", required=True)
    ap.add_argument("--adapters", required=True)
    ap.add_argument("--out", required=True)
    args = ap.parse_args()
    base, out = Path(args.base), Path(args.out)
    config = json.loads((Path(args.adapters) / "adapter_config.json").read_text())
    scale = config["lora_parameters"]["scale"]
    adapters = mx.load(str(Path(args.adapters) / "adapters.safetensors"))

    out.mkdir(parents=True, exist_ok=True)
    for f in base.iterdir():
        if f.is_file() and not f.name.endswith(".safetensors"):
            shutil.copy2(f, out / f.name)

    modules = sorted({k.rsplit(".", 1)[0] for k in adapters if k.endswith(".lora_a")})
    pending = {hf_key(m): m for m in modules}
    merged = 0
    for shard in sorted(base.glob("*.safetensors")):
        weights, metadata = mx.load(str(shard), return_metadata=True)
        for key in list(weights):
            module = pending.pop(key, None)
            if module is None:
                continue
            a = adapters[module + ".lora_a"].astype(mx.float32)  # (in, r)
            b = adapters[module + ".lora_b"].astype(mx.float32)  # (r, out)
            w = weights[key]
            delta = scale * (a @ b).T
            if delta.shape != w.shape:
                raise SystemExit(f"forma diversa per {key}: {delta.shape} contro {w.shape}")
            weights[key] = (w.astype(mx.float32) + delta).astype(w.dtype)
            merged += 1
        mx.save_safetensors(str(out / shard.name), weights, metadata=metadata or {"format": "pt"})
    if pending:
        raise SystemExit(f"pesi non trovati negli originali: {list(pending)[:5]}")
    print(f"uniti {merged} strati lineari (scala {scale}) in {out}")


if __name__ == "__main__":
    main()
