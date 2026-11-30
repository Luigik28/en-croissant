"""Confronto dei modelli sulle risposte salvate (fork, AI integrata).

  python3 report.py runs/*.jsonl [--ids-from runs/a.jsonl]

Per ogni modello e tipo di prompt: risposte, quota con problemi del controllo (mosse, case o
numeri non nei dati, notazione italiana), problemi medi, quota con ripetizioni (> 0,2), parole
medie, quota in inglese, tempo medio. Con --ids-from il confronto usa solo i prompt di quel file;
con --prompts i problemi si ricalcolano con il controllo attuale (dopo una modifica di check).
"""

import argparse
import os
import statistics

import aitools


def summarize(rows):
    n = len(rows)
    if n == 0:
        return None
    return {
        "n": n,
        "con_problemi": sum(1 for r in rows if r["issues"]) / n,
        "problemi": statistics.mean(len(r["issues"]) for r in rows),
        "ripetizioni": sum(1 for r in rows if r["repetition"] > 0.2) / n,
        "parole": statistics.mean(r["words"] for r in rows),
        "inglese": sum(1 for r in rows if r["english"] > 0.1) / n,
        "ms": statistics.mean(r["ms"] for r in rows),
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("files", nargs="+")
    ap.add_argument("--ids-from")
    ap.add_argument("--prompts", help="ricalcola i problemi con questi prompt")
    args = ap.parse_args()
    prompts = None
    if args.prompts:
        prompts = {p["id"]: p for p in aitools.load_jsonl(args.prompts)}
    ids = None
    if args.ids_from:
        ids = {r["id"] for r in aitools.load_jsonl(args.ids_from)}
    print(f"{'modello':28} {'tipo':8} {'n':>4} {'con probl.':>10} {'probl.':>6} "
          f"{'ripet.':>6} {'parole':>6} {'ingl.':>5} {'ms':>6}")
    for path in args.files:
        rows = [r for r in aitools.load_jsonl(path) if ids is None or r["id"] in ids]
        if prompts:
            rows = [{**r, **aitools.assess(prompts[r["id"]], r["text"])} for r in rows]
        name = os.path.basename(path).replace(".jsonl", "")
        kinds = ["tutti"] + sorted({r["kind"] for r in rows})
        for kind in kinds:
            s = summarize([r for r in rows if kind == "tutti" or r["kind"] == kind])
            if not s:
                continue
            print(f"{name[:28]:28} {kind:8} {s['n']:4} {s['con_problemi']:10.0%} "
                  f"{s['problemi']:6.2f} {s['ripetizioni']:6.0%} {s['parole']:6.0f} "
                  f"{s['inglese']:5.0%} {s['ms']:6.0f}")
        print()


if __name__ == "__main__":
    main()
