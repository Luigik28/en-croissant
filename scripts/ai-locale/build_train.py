"""Dati di allenamento per l'AI integrata (fork): prompt veri + risposte del modello maestro
(Gemma 12B), nel formato chat di mlx-lm (`train.jsonl`, `valid.jsonl`).

Si tengono solo le risposte che passano il controllo: nessuna mossa, casa o numero fuori dai
dati, niente ripetizioni né inglese, risposta finita (non troncata) e di lunghezza giusta.

  python3 build_train.py --prompts data/prompts.jsonl --teacher data/gemma-train.jsonl \\
      --out data/train
"""

import argparse
import os
import random

import aitools

# Parole accettate per tipo: le spiegazioni delle mosse al massimo 100 (system prompt).
WORDS = {"move": (35, 130), "aspect": (60, 190), "lesson": (80, 280), "group": (80, 280),
         "opening": (80, 280), "verify": (60, 230)}


def good(row):
    lo, hi = WORDS.get(row["kind"], (30, 300))
    return (not row["issues"] and row["repetition"] <= 0.12 and row["english"] <= 0.05
            and row.get("finish") == "stop" and lo <= row["words"] <= hi)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--prompts", required=True)
    ap.add_argument("--teacher", required=True, nargs="+")
    ap.add_argument("--out", required=True)
    ap.add_argument("--valid", type=float, default=0.05)
    args = ap.parse_args()

    prompts = {p["id"]: p for p in aitools.load_jsonl(args.prompts)}
    answers = {}
    for path in args.teacher:
        for r in aitools.load_jsonl(path):
            if r["split"] == "train" and good(r):
                answers[r["id"]] = r
    rows = []
    rejected = {}
    for path in args.teacher:
        for r in aitools.load_jsonl(path):
            if r["split"] == "train" and r["id"] not in answers:
                rejected[r["kind"]] = rejected.get(r["kind"], 0) + 1
    for pid, a in answers.items():
        p = prompts[pid]
        rows.append({"kind": p["kind"], "messages": [
            {"role": "system", "content": p["system"]},
            {"role": "user", "content": p["user"]},
            {"role": "assistant", "content": a["text"]},
        ]})
    random.Random(7).shuffle(rows)
    n_valid = max(10, int(len(rows) * args.valid))
    os.makedirs(args.out, exist_ok=True)
    for name, part in (("valid", rows[:n_valid]), ("train", rows[n_valid:])):
        with open(os.path.join(args.out, name + ".jsonl"), "w", encoding="utf-8") as f:
            for r in part:
                f.write(aitools.json.dumps({"messages": r["messages"]}, ensure_ascii=False)
                        + "\n")
    kinds = {}
    for r in rows:
        kinds[r["kind"]] = kinds.get(r["kind"], 0) + 1
    print(f"esempi: {len(rows)} ({n_valid} di validazione); per tipo {kinds}")
    print(f"scartati: {rejected}")


if __name__ == "__main__":
    main()
