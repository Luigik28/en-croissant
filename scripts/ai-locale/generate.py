"""Risposte di un modello ai prompt esportati (fork, AI integrata).

Riprende da dove si era fermato: i prompt già presenti nel file di uscita si saltano.

Esempi:
  # Gemma 12B in LM Studio, risposte di riferimento e dati di allenamento
  python3 generate.py --prompts data/prompts.jsonl --out data/gemma.jsonl \\
      --url http://localhost:1234/v1 --model google/gemma-4-12b-qat \\
      --extra '{"reasoning_effort": "none"}' --workers 3
  # un modello piccolo con llama-server già acceso
  python3 generate.py --prompts data/prompts.jsonl --split eval --out runs/qwen.jsonl \\
      --url http://127.0.0.1:18080/v1 --model qwen
"""

import argparse
import json
import random
import sys
import threading
from concurrent.futures import ThreadPoolExecutor, as_completed

import aitools


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--prompts", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--url", required=True)
    ap.add_argument("--model", required=True)
    ap.add_argument("--key")
    ap.add_argument("--split", help="solo train o eval")
    ap.add_argument("--kinds", help="tipi separati da virgole (move,aspect,...)")
    ap.add_argument("--limit", type=int, help="al massimo N prompt per tipo")
    ap.add_argument("--shuffle", action="store_true",
                    help="ordine casuale (fisso) prima del limite: i prompt delle mosse sono "
                         "in ordine di categoria")
    ap.add_argument("--workers", type=int, default=1)
    ap.add_argument("--temperature", type=float, default=0.3)
    ap.add_argument("--extra", help="campi JSON in più nella richiesta")
    args = ap.parse_args()

    prompts = aitools.load_jsonl(args.prompts)
    if args.split:
        prompts = [p for p in prompts if p["split"] == args.split]
    if args.kinds:
        kinds = set(args.kinds.split(","))
        prompts = [p for p in prompts if p["kind"] in kinds]
    if args.shuffle:
        random.Random(11).shuffle(prompts)
    if args.limit:
        count, kept = {}, []
        for p in prompts:
            count[p["kind"]] = count.get(p["kind"], 0) + 1
            if count[p["kind"]] <= args.limit:
                kept.append(p)
        prompts = kept
    done = {r["id"] for r in aitools.load_jsonl(args.out)}
    todo = [p for p in prompts if p["id"] not in done]
    extra = json.loads(args.extra) if args.extra else None
    print(f"{len(todo)} da fare ({len(done)} già fatti)", flush=True)

    lock = threading.Lock()

    def run(p):
        res = aitools.chat(args.url, args.model, p["system"], p["user"],
                           temperature=args.temperature,
                           max_tokens=aitools.MAX_TOKENS.get(p["kind"], 400),
                           key=args.key, extra=extra)
        row = {"id": p["id"], "kind": p["kind"], "split": p["split"], "model": args.model,
               **res, **aitools.assess(p, res["text"])}
        with lock:
            aitools.append_jsonl(args.out, row)
        return row

    failures = 0
    with ThreadPoolExecutor(max_workers=args.workers) as pool:
        futures = [pool.submit(run, p) for p in todo]
        for i, f in enumerate(as_completed(futures), 1):
            try:
                row = f.result()
                if i % 20 == 0 or i == len(todo):
                    print(f"{i}/{len(todo)} ultimo {row['ms']} ms, problemi {len(row['issues'])}",
                          flush=True)
            except Exception as e:  # noqa: BLE001 - si continua con gli altri prompt
                failures += 1
                print(f"errore: {e}", file=sys.stderr, flush=True)
                if failures > 20:
                    print("troppi errori, mi fermo", file=sys.stderr)
                    pool.shutdown(cancel_futures=True)
                    sys.exit(1)


if __name__ == "__main__":
    main()
