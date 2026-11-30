#!/bin/zsh
# Specializzazione dell'AI integrata (fork): allenamento LoRA con MLX sul Mac, unione degli
# adattatori nei pesi originali, conversione in GGUF (script di llama.cpp) e quantizzazione.
#
#   ROOT=/Volumes/SSD/EnCroissant-AI BASE=models/hf/Qwen3.5-0.8B EPOCHS=2 NAME=scacchi-v1 \
#     scripts/ai-locale/train.sh
#   # modello da 2B: pezzi più piccoli e più quantizzazioni
#   BASE=models/hf/Qwen3.5-2B CHUNK=48 QUANT="Q4_K_M IQ4_XS Q3_K_M" NAME=scacchi-2b ./train.sh
#
# Prima scaricare Gemma da LM Studio (`lms unload --all`): l'allenamento usa 6-7 GB.
# Cartelle sotto ROOT: tools/venv (mlx-lm), tools/venv-convert (torch, gguf), tools/llama-src
# (sorgenti di llama.cpp della stessa versione dell'app), bin/llama-*/ (llama-quantize,
# llama-imatrix), data/train (train.jsonl e valid.jsonl di build_train.py).
# Con IMATRIX=1 (predefinito) la quantizzazione usa una matrice d'importanza calcolata sui testi
# di allenamento: conta soprattutto sotto i 4 bit (IQ4_XS, Q3_K_M).
set -euo pipefail

HERE=${0:A:h}
ROOT=${ROOT:-/Volumes/SSD/EnCroissant-AI}
BASE=$ROOT/${BASE:-models/hf/Qwen3.5-0.8B}
DATA=$ROOT/${DATA:-data/train}
EPOCHS=${EPOCHS:-2}
CHUNK=${CHUNK:-96}
NAME=${NAME:-scacchi-$(date +%Y%m%d-%H%M)}
RUN=$ROOT/runs/$NAME
QUANT=${QUANT:-Q4_K_M}
IMATRIX=${IMATRIX:-1}
LLAMA_BIN=$(ls -d $ROOT/bin/llama-b* | tail -1)

mkdir -p $RUN
echo "== allenamento ($EPOCHS epoche) in $RUN"
$ROOT/tools/venv/bin/python $HERE/train_lora.py --model $BASE --data $DATA \
  --out $RUN/adapters --epochs $EPOCHS --chunk $CHUNK 2>&1 | grep --line-buffered -v Warning \
  | tee $RUN/train.log

echo "== unione degli adattatori nei pesi originali"
$ROOT/tools/venv/bin/python $HERE/merge_lora.py --base $BASE --adapters $RUN/adapters \
  --out $RUN/merged

echo "== conversione in GGUF"
$ROOT/tools/venv-convert/bin/python $ROOT/tools/llama-src/convert_hf_to_gguf.py $RUN/merged \
  --outtype f16 --outfile $RUN/model-f16.gguf 2>&1 | grep -vE "Writing:" | tail -2

IMAT=()
if [[ $IMATRIX == 1 ]]; then
  echo "== matrice d'importanza"
  $ROOT/tools/venv/bin/python - $DATA/train.jsonl $RUN/calibrazione.txt <<'PY'
import json, sys
with open(sys.argv[1], encoding="utf-8") as f, open(sys.argv[2], "w", encoding="utf-8") as out:
    for i, line in enumerate(f):
        if i >= 300:
            break
        m = json.loads(line)["messages"]
        out.write(m[-2]["content"] + "\n\n" + m[-1]["content"] + "\n\n")
PY
  (cd $LLAMA_BIN && ./llama-imatrix -m $RUN/model-f16.gguf -f $RUN/calibrazione.txt \
    -o $RUN/imatrix.gguf --chunks 150 -ngl 999 2>&1 | tail -1)
  rm -f $RUN/calibrazione.txt
  IMAT=(--imatrix $RUN/imatrix.gguf)
fi

for q in ${=QUANT}; do
  echo "== quantizzazione $q"
  (cd $LLAMA_BIN && ./llama-quantize $IMAT $RUN/model-f16.gguf $RUN/$NAME-$q.gguf $q 2>&1 | tail -1)
  ls -la $RUN/$NAME-$q.gguf
  shasum -a 256 $RUN/$NAME-$q.gguf
done
rm -f $RUN/model-f16.gguf
