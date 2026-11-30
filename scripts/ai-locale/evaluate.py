"""Valuta un modello GGUF sui prompt di valutazione (fork, AI integrata): avvia llama-server
con le stesse impostazioni dell'app, fa rispondere il modello e lo chiude.

  python3 evaluate.py --server bin/llama-b12849/llama-server --gguf models/X.gguf \\
      --prompts data/prompts.jsonl --out runs/X.jsonl --limit 40 \\
      --server-args "--reasoning-budget 0"
"""

import argparse
import os
import shlex
import subprocess
import sys

import aitools

HERE = os.path.dirname(os.path.abspath(__file__))
PORT = 18080


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--gguf", required=True)
    ap.add_argument("--prompts", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--split", default="eval")
    ap.add_argument("--limit", type=int)
    ap.add_argument("--kinds")
    ap.add_argument("--shuffle", action="store_true",
                    help="ordine casuale fisso: le mosse includono anche le mosse buone")
    ap.add_argument("--ctx", type=int, default=8192)
    ap.add_argument("--server-args", default="")
    args = ap.parse_args()
    # Il server parte nella sua cartella (per le librerie): percorsi assoluti.
    args.server = os.path.abspath(args.server)
    args.gguf = os.path.abspath(args.gguf)

    log = open(args.out + ".server.log", "w")
    cmd = [args.server, "--model", args.gguf, "--alias", "candidate", "--host", "127.0.0.1",
           "--port", str(PORT), "--ctx-size", str(args.ctx), "--parallel", "1",
           "--n-gpu-layers", "999", "--no-webui", *shlex.split(args.server_args)]
    server = subprocess.Popen(cmd, stdout=log, stderr=log,
                              cwd=os.path.dirname(os.path.abspath(args.server)))
    try:
        if not aitools.wait_ready(f"http://127.0.0.1:{PORT}"):
            sys.exit("il server non è partito: vedi " + log.name)
        gen = [sys.executable, os.path.join(HERE, "generate.py"), "--prompts", args.prompts,
               "--out", args.out, "--url", f"http://127.0.0.1:{PORT}/v1", "--model",
               "candidate", "--split", args.split]
        if args.limit:
            gen += ["--limit", str(args.limit)]
        if args.kinds:
            gen += ["--kinds", args.kinds]
        if args.shuffle:
            gen.append("--shuffle")
        subprocess.run(gen, check=True)
    finally:
        server.terminate()
        server.wait(timeout=30)


if __name__ == "__main__":
    main()
